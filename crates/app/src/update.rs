//! 自动更新：支持 GitHub 与 Gitee 双源 Releases 扫描（国内用户 GitHub 超时或受限时自动回退 Gitee），
//! 发现新版本只提示，用户确认后才下载、校验、替换 exe 并自动重启。
//!
//! 配置在 `%LOCALAPPDATA%\RustLeague\update.json`：`repo`（默认 `aredddd/RustLeague`）、
//! `gitee_repo`（默认 `loneliness-leads-to-illusion/RustLeague`，留空则不走 Gitee 回退）、`source`（`auto` / `github` / `gitee`）、
//! `enabled`、`check_hours`、`include_prerelease`、`token`（GitHub 可选）、`gitee_token`（Gitee 可选）。
//! 仅允许 https 访问官方源与官方下载跳转。

use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use flow::{Phase, model::ToastKind};
use gpui::{AppContext, Context, Entity};
use serde_json::Value;

use crate::{diag, store::Store};

pub const REPO: &str = "aredddd/RustLeague";
pub const GITEE_REPO: &str = "loneliness-leads-to-illusion/RustLeague";
pub const RELAUNCH_FLAG: &str = "--relaunch";
const VERSION: &str = env!("CARGO_PKG_VERSION");

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const META_TIMEOUT: Duration = Duration::from_secs(18);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(900);
const MAX_META: usize = 4 << 20;
const MAX_ASSET: usize = 300 << 20;
const MAX_EXE: usize = 300 << 20;
/// 首次自动检查等界面和客户端都稳定下来再做
const FIRST_DELAY: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    GitHub,
    Gitee,
}

impl Source {
    pub const fn label(self) -> &'static str {
        match self {
            Source::GitHub => "GitHub",
            Source::Gitee => "Gitee",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SourcePref {
    /// 优先 GitHub，超时/失败时自动回退 Gitee
    #[default]
    Auto,
    /// 优先 Gitee，超时/失败时自动回退 GitHub
    Gitee,
    /// 仅 GitHub
    GitHubOnly,
}

impl SourcePref {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "gitee" => Some(Self::Gitee),
            "github" => Some(Self::GitHubOnly),
            _ => None,
        }
    }

    fn order(self, cfg: &Config) -> Vec<Source> {
        let has_gh = valid_repo(&cfg.repo);
        let has_gitee = valid_repo(&cfg.gitee_repo);
        let mut out = Vec::new();
        match self {
            Self::Auto => {
                if has_gh {
                    out.push(Source::GitHub);
                }
                if has_gitee {
                    out.push(Source::Gitee);
                }
            }
            Self::Gitee => {
                if has_gitee {
                    out.push(Source::Gitee);
                }
                if has_gh {
                    out.push(Source::GitHub);
                }
            }
            Self::GitHubOnly => {
                if has_gh {
                    out.push(Source::GitHub);
                }
            }
        }
        out
    }
}

/// `update.json` 的内容。文件不存在时写一份默认骨架，方便用户改仓库、切换镜像源或填 token。
#[derive(Clone, Debug)]
struct Config {
    repo: String,
    gitee_repo: String,
    source: SourcePref,
    enabled: bool,
    check_hours: u64,
    include_prerelease: bool,
    token: String,
    gitee_token: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            repo: REPO.into(),
            gitee_repo: GITEE_REPO.into(),
            source: SourcePref::Auto,
            enabled: true,
            check_hours: 6,
            include_prerelease: false,
            token: String::new(),
            gitee_token: String::new(),
        }
    }
}

impl Config {
    fn load(write_skeleton: bool) -> Self {
        let mut cfg = Self::default();
        if cfg!(test) || cfg!(feature = "shots") {
            return cfg;
        }
        let path = config_path();
        match std::fs::read(&path) {
            Ok(bytes) => {
                if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                    if let Some(s) = v["repo"].as_str().map(str::trim).filter(|s| valid_repo(s)) {
                        cfg.repo = s.to_string();
                    }
                    if let Some(s) = v["gitee_repo"].as_str().map(str::trim) {
                        if s.is_empty() {
                            cfg.gitee_repo.clear();
                        } else if valid_repo(s) {
                            cfg.gitee_repo = s.to_string();
                        }
                    }
                    if let Some(pref) = v["source"].as_str().and_then(SourcePref::parse) {
                        cfg.source = pref;
                    }
                    if let Some(b) = v["enabled"].as_bool() {
                        cfg.enabled = b;
                    }
                    if let Some(h) = v["check_hours"].as_u64() {
                        cfg.check_hours = h.clamp(1, 24 * 7);
                    }
                    if let Some(b) = v["include_prerelease"].as_bool() {
                        cfg.include_prerelease = b;
                    }
                    if let Some(s) = v["token"].as_str() {
                        cfg.token = s.trim().to_string();
                    }
                    if let Some(s) = v["gitee_token"].as_str() {
                        cfg.gitee_token = s.trim().to_string();
                    }
                }
            }
            Err(_) if write_skeleton && !path.exists() => {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let skeleton = format!(
                    "{{\n  \"repo\": \"{REPO}\",\n  \"gitee_repo\": \"{GITEE_REPO}\",\n  \"source\": \"auto\",\n  \"enabled\": true,\n  \"check_hours\": 6,\n  \"include_prerelease\": false,\n  \"token\": \"\",\n  \"gitee_token\": \"\"\n}}\n"
                );
                let _ = std::fs::write(&path, skeleton);
            }
            Err(_) => {}
        }
        cfg
    }
}

fn config_path() -> PathBuf {
    diag::path().with_file_name("update.json")
}

fn valid_repo(text: &str) -> bool {
    let mut parts = text.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    let ok = |s: &str| {
        !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    };
    ok(owner) && ok(name)
}

/// 一个可安装的新版本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// 归一化后的版本号，如 `0.5.5`
    pub version: String,
    pub tag: String,
    pub url: String,
    pub asset: String,
    pub size: u64,
    pub zip: bool,
    pub source: Source,
}

#[derive(Clone, Debug)]
pub enum State {
    Idle,
    Checking,
    Available(Release),
    Downloading(String),
    Applying(String),
}

enum Checked {
    UpToDate,
    Available(Release),
}

pub struct Updater {
    store: Entity<Store>,
    cfg: Config,
    state: State,
    dismissed: Option<String>,
}

impl Updater {
    /// `auto` 为真才启动定时自动检查（模拟后台模式下不联网也不落盘）。
    pub fn new(store: Entity<Store>, auto: bool, cx: &mut Context<Self>) -> Self {
        let cfg = Config::load(auto);
        if !cfg.enabled {
            diag::line(format_args!("自动更新：已在 update.json 中关闭"));
        } else if auto {
            let every = Duration::from_secs(cfg.check_hours * 3600);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FIRST_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    if this.cfg.enabled {
                        this.check(false, cx);
                    }
                });
                loop {
                    cx.background_executor().timer(every).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.cfg.enabled {
                            this.check(false, cx);
                        }
                    });
                }
            })
            .detach();
        }
        Self { store, cfg, state: State::Idle, dismissed: None }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn tray_label(&self) -> String {
        match &self.state {
            State::Idle => "检查更新".into(),
            State::Checking => "正在检查更新…".into(),
            State::Available(r) => format!("发现新版本 v{}（点击更新）", r.version),
            State::Downloading(v) => format!("正在下载 v{v}…"),
            State::Applying(v) => format!("正在更新到 v{v}…"),
        }
    }

    pub fn tray_enabled(&self) -> bool {
        !matches!(self.state, State::Checking | State::Downloading(_) | State::Applying(_))
    }

    /// 托盘菜单入口：有待装版本就直接装，否则手动检查一次。
    pub fn trigger(&mut self, cx: &mut Context<Self>) {
        match self.state {
            State::Available(_) => self.install(cx),
            State::Checking | State::Downloading(_) | State::Applying(_) => {}
            State::Idle => self.check(true, cx),
        }
    }

    pub fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(self.state, State::Checking | State::Downloading(_) | State::Applying(_)) {
            if manual {
                toast(&self.store, cx, ToastKind::Info, "正在处理更新，请稍候");
            }
            return;
        }
        if !manual && !self.cfg.enabled {
            return;
        }
        let cfg = self.cfg.clone();
        self.state = State::Checking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { fetch_latest(&cfg) }).await;
            let _ = this.update(cx, |this, cx| this.on_checked(manual, result, cx));
        })
        .detach();
    }

    fn on_checked(&mut self, manual: bool, result: Result<Checked, String>, cx: &mut Context<Self>) {
        self.state = State::Idle;
        match result {
            Ok(Checked::UpToDate) => {
                diag::line(format_args!("自动更新：已是最新版本 v{VERSION}"));
                if manual {
                    toast(&self.store, cx, ToastKind::Info, format!("已是最新版本 v{VERSION}"));
                }
            }
            Ok(Checked::Available(r)) => {
                if !manual && self.dismissed.as_deref() == Some(r.version.as_str()) {
                    diag::line(format_args!("自动更新：新版本 v{} 已忽略", r.version));
                } else {
                    diag::line(format_args!("自动更新：发现新版本 v{}（来源 {}，当前 v{VERSION}）", r.version, r.source.label()));
                    self.state = State::Available(r);
                }
            }
            Err(e) => {
                diag::line(format_args!("检查更新失败：{e}"));
                if manual {
                    toast(&self.store, cx, ToastKind::Error, format!("检查更新失败：{e}"));
                }
            }
        }
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let State::Available(r) = &self.state {
            self.dismissed = Some(r.version.clone());
            diag::line(format_args!("自动更新：忽略新版本 v{}", r.version));
        }
        self.state = State::Idle;
        cx.notify();
    }

    /// 用户点确认后：下载（主源失败时自动回退备用源）→ 解出/校验新 exe → 替换并拉起新进程 → 本进程重启退出。
    pub fn install(&mut self, cx: &mut Context<Self>) {
        let phase = self.store.read(cx).model.phase;
        if matches!(
            phase,
            Phase::Matchmaking | Phase::ReadyCheck | Phase::ChampSelect | Phase::GameStart | Phase::InGame | Phase::Reconnect
        ) {
            toast(&self.store, cx, ToastKind::Error, "正在对局/选人中，暂时不能更新，结束后再试");
            return;
        }
        let State::Available(r) = self.state.clone() else { return };
        diag::line(format_args!("开始下载新版本 v{}（{} · {}）", r.version, r.source.label(), r.asset));
        self.state = State::Downloading(r.version.clone());
        cx.notify();
        let store = self.store.clone();
        let cfg = self.cfg.clone();
        cx.spawn(async move |this, cx| {
            let release = r.clone();
            let staged = match cx.background_spawn(async move { download_with_fallback(&release, &cfg) }).await {
                Ok(path) => path,
                Err(e) => {
                    diag::line(format_args!("下载更新失败：{e}"));
                    let _ = this.update(cx, |this, cx| {
                        // 下载失败保留 Available 状态，方便用户直接重试
                        this.state = State::Available(r.clone());
                        toast(&store, cx, ToastKind::Error, format!("下载更新失败：{e}"));
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.state = State::Applying(r.version.clone());
                cx.notify();
            });
            let swap = cx.background_spawn(async move { swap_and_spawn(&staged) }).await;
            match swap {
                Ok(()) => {
                    let _ = this.update(cx, |_, cx| {
                        diag::line(format_args!("更新已就绪，正在重启到 v{}", r.version));
                        crate::shell::quit_for_update(cx);
                    });
                }
                Err(e) => {
                    diag::line(format_args!("替换程序失败：{e}"));
                    let _ = this.update(cx, |this, cx| {
                        this.state = State::Available(r.clone());
                        toast(&store, cx, ToastKind::Error, format!("更新失败：{e}"));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}

fn toast(store: &Entity<Store>, cx: &mut Context<Updater>, kind: ToastKind, text: impl Into<String>) {
    let text = text.into();
    store.update(cx, |s, cx| {
        let now = s.now();
        s.model.toast(kind, text, now);
        cx.notify();
    });
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| format!("初始化网络线程失败：{e}"))
}

fn fetch_latest(cfg: &Config) -> Result<Checked, String> {
    let rt = runtime()?;
    rt.block_on(async {
        let sources = cfg.source.order(cfg);
        if sources.is_empty() {
            return Err("未配置有效的更新仓库".into());
        }
        let mut last_err = None;
        for (idx, source) in sources.iter().copied().enumerate() {
            match fetch_from_source(cfg, source).await {
                Ok(checked) => return Ok(checked),
                Err(err) => {
                    if idx + 1 < sources.len() {
                        diag::line(format_args!(
                            "自动更新：{} 检查失败（{err}），自动回退 {}",
                            source.label(),
                            sources[idx + 1].label()
                        ));
                    }
                    last_err = Some(format!("{}：{err}", source.label()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| "所有更新源均不可用".into()))
    })
}

async fn fetch_from_source(cfg: &Config, source: Source) -> Result<Checked, String> {
    let (url, headers) = match source {
        Source::GitHub => {
            let url = format!("https://api.github.com/repos/{}/releases?per_page=20", cfg.repo);
            let mut headers = vec![
                ("Accept".to_string(), "application/vnd.github+json".to_string()),
                ("X-GitHub-Api-Version".to_string(), "2022-11-28".to_string()),
            ];
            if !cfg.token.is_empty() {
                headers.push(("Authorization".to_string(), format!("Bearer {}", cfg.token)));
            }
            (url, headers)
        }
        Source::Gitee => {
            let url = format!("https://gitee.com/api/v5/repos/{}/releases?page=1&per_page=20&direction=desc", cfg.gitee_repo);
            let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
            if !cfg.gitee_token.is_empty() {
                headers.push(("Authorization".to_string(), format!("Bearer {}", cfg.gitee_token)));
            }
            (url, headers)
        }
    };
    let reply = fetch_follow(&url, &headers, MAX_META, META_TIMEOUT, false).await?;
    let list: Value = serde_json::from_slice(&reply.body).map_err(|_| "更新服务器返回的数据格式不对".to_string())?;
    let current = parse_version(VERSION).ok_or("当前版本号无法解析")?;
    select_latest_release(&list, current, cfg.include_prerelease, source)
}

fn select_latest_release(
    list: &Value,
    current: (u32, u32, u32),
    include_prerelease: bool,
    source: Source,
) -> Result<Checked, String> {
    let items = list.as_array().ok_or("更新服务器返回的数据格式不对")?;
    let mut best: Option<(Release, (u32, u32, u32))> = None;
    for item in items {
        if item["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        if !include_prerelease && item["prerelease"].as_bool().unwrap_or(false) {
            continue;
        }
        let tag = item["tag_name"].as_str().unwrap_or("");
        let name = item["name"].as_str().unwrap_or("");
        let Some(ver) = parse_version(tag).or_else(|| parse_version(name)) else { continue };
        if ver <= current || best.as_ref().is_some_and(|(_, b)| *b >= ver) {
            continue;
        }
        let Some(assets) = item["assets"].as_array() else { continue };
        let Some((asset, url, size, zip)) = pick_asset(assets) else { continue };
        let version = format!("{}.{}.{}", ver.0, ver.1, ver.2);
        best = Some((Release { version, tag: tag.to_string(), url, asset, size, zip, source }, ver));
    }
    Ok(match best {
        Some((r, _)) => Checked::Available(r),
        None => Checked::UpToDate,
    })
}

/// 取类似 `v0.5.5` 或 `RustLeague v0.5.5` 里的前三段数字。
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let mut nums = text[start..].split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let major = nums.next()?.parse().ok()?;
    let minor = nums.next()?.parse().ok()?;
    let patch = nums.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// 优先 `.exe`，没有才用 `.zip`；只认名字带 rustleague 的附件，忽略校验文件与源码归档。
fn pick_asset(assets: &[Value]) -> Option<(String, String, u64, bool)> {
    let mut chosen: Option<(String, String, u64, bool)> = None;
    for a in assets {
        let Some(url) = a["browser_download_url"].as_str().filter(|u| u.starts_with("https://")) else { continue };
        let name = a["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .or_else(|| url.split('?').next().and_then(|u| u.rsplit('/').next()))
            .unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if !lower.contains("rustleague") {
            continue;
        }
        let zip = lower.ends_with(".zip");
        if !lower.ends_with(".exe") && !zip {
            continue;
        }
        let size = a["size"].as_u64().unwrap_or(0);
        let better = match &chosen {
            None => true,
            Some((_, _, _, was_zip)) => *was_zip && !zip,
        };
        if better {
            chosen = Some((name.to_string(), url.to_string(), size, zip));
        }
    }
    chosen
}

fn download_with_fallback(primary: &Release, cfg: &Config) -> Result<PathBuf, String> {
    match download_and_extract(primary) {
        Ok(path) => Ok(path),
        Err(first_err) => {
            // 国内常见场景：GitHub API 元数据能通，但 release-assets 下载超时/断流；自动回退备用源拉取同版本
            let alt = cfg.source.order(cfg).into_iter().find(|&s| s != primary.source);
            let Some(alt_source) = alt else {
                return Err(first_err);
            };
            diag::line(format_args!(
                "自动更新：从 {} 下载失败（{first_err}），尝试回退 {} 下载",
                primary.source.label(),
                alt_source.label()
            ));
            let rt = runtime()?;
            let alt_release = rt.block_on(fetch_from_source(cfg, alt_source)).ok().and_then(|c| match c {
                Checked::Available(r) if parse_version(&r.version) >= parse_version(&primary.version) => Some(r),
                _ => None,
            });
            let Some(alt_release) = alt_release else {
                return Err(first_err);
            };
            download_and_extract(&alt_release).map_err(|e| format!("{first_err}；回退 {} 也失败：{e}", alt_source.label()))
        }
    }
}

fn download_and_extract(r: &Release) -> Result<PathBuf, String> {
    let rt = runtime()?;
    let bytes = rt.block_on(async {
        let headers = vec![("Accept".to_string(), "application/octet-stream".to_string())];
        let reply = fetch_follow(&r.url, &headers, MAX_ASSET, DOWNLOAD_TIMEOUT, true).await?;
        if let Some(n) = reply.length
            && n as usize != reply.body.len()
        {
            return Err(format!("下载不完整（{}/{} 字节）", reply.body.len(), n));
        }
        Ok(reply.body)
    })?;
    if r.size > 0 && bytes.len() as u64 != r.size {
        return Err(format!("下载文件大小不符（收到 {}，应为 {} 字节）", bytes.len(), r.size));
    }
    let exe = if r.zip { extract_zip_exe(&bytes)? } else { bytes };
    if exe.len() < 1024 || exe.len() > MAX_EXE || !exe.starts_with(b"MZ") {
        return Err("下载到的文件不是有效的 Windows 程序".into());
    }
    let dir = diag::path().with_file_name("update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建更新目录：{e}"))?;
    let target = dir.join("RustLeague.exe");
    let tmp = dir.join("RustLeague.exe.tmp");
    std::fs::write(&tmp, &exe).map_err(|e| format!("写入新版本失败：{e}"))?;
    // Windows 下 std::fs::rename 目标已存在会失败，先清理残留文件
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&tmp, &target).map_err(|e| format!("保存新版本失败：{e}"))?;
    Ok(target)
}

/// 极简 zip 读取：按中央目录找到根目录或子目录里的 `RustLeague.exe`，支持存储和 deflate。
fn extract_zip_exe(zip: &[u8]) -> Result<Vec<u8>, String> {
    if zip.len() < 22 {
        return Err("更新包不是有效的 zip".into());
    }
    let u16_at = |p: usize| -> Result<u16, String> {
        zip.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| "更新包结构损坏".to_string())
    };
    let u32_at = |p: usize| -> Result<u32, String> {
        zip.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "更新包结构损坏".to_string())
    };
    let mut eocd = None;
    let lowest = zip.len().saturating_sub(65_557);
    let mut i = zip.len() - 22;
    loop {
        if u32_at(i)? == 0x0605_4b50 {
            eocd = Some(i);
            break;
        }
        if i <= lowest {
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or("更新包不是有效的 zip（找不到目录）")?;
    let count = u16_at(eocd + 10)? as usize;
    let cd_size = u32_at(eocd + 12)? as usize;
    let cd_off = u32_at(eocd + 16)? as usize;
    if cd_off.checked_add(cd_size).is_none_or(|end| end > zip.len()) {
        return Err("更新包结构损坏".into());
    }
    let mut p = cd_off;
    let mut found: Option<(usize, u16, usize, usize)> = None;
    for _ in 0..count {
        if u32_at(p)? != 0x0201_4b50 {
            return Err("更新包结构损坏".into());
        }
        let method = u16_at(p + 10)?;
        let comp = u32_at(p + 20)? as usize;
        let uncomp = u32_at(p + 24)? as usize;
        let name_len = u16_at(p + 28)? as usize;
        let extra_len = u16_at(p + 30)? as usize;
        let comment_len = u16_at(p + 32)? as usize;
        let local = u32_at(p + 42)? as usize;
        let name = zip.get(p + 46..p + 46 + name_len).ok_or("更新包结构损坏")?;
        let base = name.rsplit(|&b| b == b'/' || b == b'\\').next().unwrap_or(b"");
        if base.eq_ignore_ascii_case(b"RustLeague.exe") {
            found = Some((local, method, comp, uncomp));
            break;
        }
        p += 46 + name_len + extra_len + comment_len;
    }
    let (local, method, comp, uncomp) = found.ok_or("更新包里没有找到 RustLeague.exe")?;
    if uncomp > MAX_EXE {
        return Err("更新包里的程序过大".into());
    }
    if u32_at(local)? != 0x0403_4b50 {
        return Err("更新包结构损坏".into());
    }
    let start = local + 30 + u16_at(local + 26)? as usize + u16_at(local + 28)? as usize;
    let end = start.checked_add(comp).ok_or("更新包结构损坏")?;
    let data = zip.get(start..end).ok_or("更新包结构损坏")?;
    let exe = match method {
        0 => data.to_vec(),
        8 => {
            let mut out = Vec::with_capacity(uncomp);
            let decoder = flate2::read::DeflateDecoder::new(data);
            decoder.take(uncomp as u64 + 1).read_to_end(&mut out).map_err(|e| format!("解压更新包失败：{e}"))?;
            out
        }
        other => return Err(format!("更新包使用了不支持的压缩方式（{other}）")),
    };
    if exe.len() != uncomp {
        return Err("更新包解压大小不符".into());
    }
    Ok(exe)
}

/// 替换当前 exe 并拉起新进程。运行中的 exe 允许先改名再写新文件，失败则回滚。
fn swap_and_spawn(staged: &Path) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = staged;
        Err("当前系统不支持自动替换，请手动下载新版本".into())
    }
    #[cfg(windows)]
    {
        use std::process::{Command, Stdio};
        let current = std::env::current_exe().map_err(|e| format!("找不到当前程序位置：{e}"))?;
        let name = current.file_name().and_then(|s| s.to_str()).unwrap_or("RustLeague.exe").to_string();
        let backup = current.with_file_name(format!("{name}.old"));
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(&current, &backup).map_err(|e| format!("无法移开正在运行的旧版本：{e}"))?;
        if let Err(e) = std::fs::copy(staged, &current) {
            let _ = std::fs::rename(&backup, &current);
            return Err(format!("写入新版本失败：{e}"));
        }
        let _ = std::fs::remove_file(staged);
        let spawned = Command::new(&current)
            .arg(RELAUNCH_FLAG)
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&current);
                let _ = std::fs::rename(&backup, &current);
                Err(format!("启动新版本失败：{e}"))
            }
        }
    }
}

/// 新进程启动时等待旧进程退出（避免单实例锁冲突），然后清掉 `<exe>.old` 备份。
pub fn wait_and_cleanup(pid: u32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, 15_000);
            let _ = CloseHandle(handle);
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
    if let Ok(current) = std::env::current_exe() {
        let name = current.file_name().and_then(|s| s.to_str()).unwrap_or("RustLeague.exe");
        let backup = current.with_file_name(format!("{name}.old"));
        for _ in 0..5 {
            if !backup.exists() || std::fs::remove_file(&backup).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

struct Reply {
    status: u16,
    location: Option<String>,
    length: Option<u64>,
    body: Vec<u8>,
}

fn is_github_host(host: &str) -> bool {
    host == "api.github.com" || host == "github.com" || host.ends_with(".githubusercontent.com")
}

fn is_gitee_host(host: &str) -> bool {
    host == "gitee.com" || host.ends_with(".gitee.com") || host.ends_with(".gitee.io")
}

fn is_public_domain(host: &str) -> bool {
    !host.is_empty()
        && host.contains('.')
        && !host.eq_ignore_ascii_case("localhost")
        && !host.ends_with(".local")
        && host.parse::<std::net::IpAddr>().is_err()
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn allowed_host(host: &str, allow_gitee_cdn: bool) -> bool {
    is_github_host(host) || is_gitee_host(host) || (allow_gitee_cdn && is_public_domain(host))
}

fn split_url(url: &str, allow_gitee_cdn: bool) -> Result<(String, u16, String), String> {
    let rest = url.strip_prefix("https://").ok_or("仅支持 https 地址")?;
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, format!("/{p}")),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h.to_string(), p.parse().map_err(|_| "地址端口无效".to_string())?)
        }
        _ => (authority.to_string(), 443u16),
    };
    let lower = host.to_ascii_lowercase();
    if !allowed_host(&lower, allow_gitee_cdn) {
        return Err(format!("拒绝访问未授权的主机：{host}"));
    }
    if lower.is_empty() || !lower.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return Err("更新地址无效".into());
    }
    Ok((lower, port, path))
}

fn host_header(host: &str, port: u16) -> String {
    if port == 443 { host.to_string() } else { format!("{host}:{port}") }
}

fn filter_redirect_headers(headers: &[(String, String)], same_host: bool) -> Vec<(String, String)> {
    if same_host {
        headers.to_vec()
    } else {
        // 跨主机跳转绝不转发 Authorization，防止把个人令牌泄漏给 CDN/第三方主机
        headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("authorization")).cloned().collect()
    }
}

fn resolve_location(base: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") {
        return Ok(location.to_string());
    }
    if location.starts_with('/') {
        let rest = base.strip_prefix("https://").ok_or("跳转地址无效")?;
        let authority = rest.split('/').next().unwrap_or("");
        return Ok(format!("https://{authority}{location}"));
    }
    Err("更新服务器返回了无法识别的跳转地址".into())
}

async fn fetch_once(
    url: &str,
    headers: &[(String, String)],
    max: usize,
    total: Duration,
    allow_gitee_cdn: bool,
) -> Result<(String, Reply), String> {
    tokio::time::timeout(total, async {
        use bytes::Bytes;
        use http_body_util::{BodyExt, Empty};
        use hyper::{Request, header};
        use hyper_util::rt::TokioIo;
        use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
        use tokio::net::TcpStream;
        use tokio_rustls::TlsConnector;

        let (host, port, path) = split_url(url, allow_gitee_cdn)?;
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| "连接更新服务器超时".to_string())?
            .map_err(|e| format!("连不上更新服务器：{e}"))?;
        let _ = tcp.set_nodelay(true);
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        #[allow(deprecated, reason = "与项目其他网络代码用同一个加密后端")]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("HTTPS 配置失败：{e}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(config));
        let name = ServerName::try_from(host.clone()).map_err(|_| "更新服务器地址无效".to_string())?;
        let tls = connector.connect(name, tcp).await.map_err(|e| format!("HTTPS 握手失败：{e}"))?;
        let (mut sender, conn) =
            hyper::client::conn::http1::handshake(TokioIo::new(tls)).await.map_err(|e| format!("HTTPS 握手失败：{e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let mut request = Request::get(&path)
            .header(header::HOST, host_header(&host, port))
            .header(header::USER_AGENT, format!("RustLeague/{VERSION}"))
            .header(header::ACCEPT_ENCODING, "identity");
        for (k, v) in headers {
            request = request.header(k.as_str(), v.as_str());
        }
        let request = request.body(Empty::<Bytes>::new()).map_err(|e| format!("请求构造失败：{e}"))?;
        let response = sender.send_request(request).await.map_err(|e| format!("请求更新服务器失败：{e}"))?;
        let status = response.status().as_u16();
        let location = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string);
        let length =
            response.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
        if length.is_some_and(|n| n > max as u64) {
            return Err(format!("更新服务器响应过大（{} 字节）", length.unwrap_or(0)));
        }
        let mut body = Vec::new();
        let mut incoming = response.into_body();
        while let Some(frame) = incoming.frame().await {
            let frame = frame.map_err(|e| format!("读取更新数据失败：{e}"))?;
            if let Ok(data) = frame.into_data()
                && !data.is_empty()
            {
                if body.len() + data.len() > max {
                    return Err("更新数据超过大小上限".into());
                }
                body.extend_from_slice(&data);
            }
        }
        Ok((host, Reply { status, location, length, body }))
    })
    .await
    .map_err(|_| "更新服务器回应超时".to_string())?
}

async fn fetch_follow(
    url: &str,
    headers: &[(String, String)],
    max: usize,
    total: Duration,
    is_download: bool,
) -> Result<Reply, String> {
    let deadline = tokio::time::Instant::now() + total;
    let mut current = url.to_string();
    let mut cur_headers = headers.to_vec();
    let mut allow_gitee_cdn = false;
    for _ in 0..6 {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return Err("更新服务器回应超时".into());
        }
        let (prev_host, reply) = fetch_once(&current, &cur_headers, max, left, allow_gitee_cdn).await?;
        match reply.status {
            301 | 302 | 303 | 307 | 308 => {
                let location = reply.location.ok_or("更新服务器跳转缺少地址")?;
                let next = resolve_location(&current, &location)?;
                // 仅允许从 Gitee 下载入口跳往其签名的 HTTPS 公网 CDN 节点
                if is_download && is_gitee_host(&prev_host) {
                    allow_gitee_cdn = true;
                }
                let (next_host, _, _) = split_url(&next, allow_gitee_cdn)?;
                cur_headers = filter_redirect_headers(&cur_headers, next_host == prev_host);
                current = next;
            }
            200..=299 => return Ok(reply),
            403 => return Err("更新源拒绝访问（403，可能被限流），请稍后再试".into()),
            404 => return Err("没有找到仓库或发布版本（404），请检查 update.json 里的仓库配置".into()),
            code => return Err(format!("更新服务器返回错误（{code}）")),
        }
    }
    Err("更新服务器跳转次数过多".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_three_numbers() {
        assert_eq!(parse_version("v0.5.3"), Some((0, 5, 3)));
        assert_eq!(parse_version("RustLeague v0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("0.5"), Some((0, 5, 0)));
        assert_eq!(parse_version("nightly"), None);
        assert!(parse_version("v0.5.4") <= parse_version("v0.5.5"));
        assert!(parse_version("v0.10.0") > parse_version("v0.5.9"));
    }

    #[test]
    fn exe_asset_preferred_over_zip() {
        let assets = serde_json::json!([
            {"name": "notes.json", "browser_download_url": "https://x/notes.json", "size": 1},
            {"name": "RustLeague-0.5.5.zip", "browser_download_url": "https://x/z", "size": 2},
            {"name": "RustLeague-0.5.5.exe", "browser_download_url": "https://x/e", "size": 3},
            {"name": "RustLeague-0.5.5.exe.sha256", "browser_download_url": "https://x/s", "size": 4}
        ]);
        let picked = pick_asset(assets.as_array().unwrap()).unwrap();
        assert_eq!((picked.0.as_str(), picked.1.as_str(), picked.2, picked.3), ("RustLeague-0.5.5.exe", "https://x/e", 3, false));
        let only_zip = serde_json::json!([
            {"name": "RustLeague-0.5.5.zip", "browser_download_url": "https://x/z", "size": 2}
        ]);
        assert!(pick_asset(only_zip.as_array().unwrap()).unwrap().3);
    }

    #[test]
    fn parses_gitee_releases_without_size_or_name_field() {
        let gitee_json = serde_json::json!([
            {
                "tag_name": "v0.5.5",
                "name": "RustLeague v0.5.5",
                "prerelease": false,
                "assets": [
                    { "browser_download_url": "https://gitee.com/loneliness-leads-to-illusion/RustLeague/repository/archive/v0.5.5.zip" },
                    { "browser_download_url": "https://gitee.com/loneliness-leads-to-illusion/RustLeague/releases/download/v0.5.5/RustLeague-0.5.5.zip" }
                ]
            }
        ]);
        let Checked::Available(rel) = select_latest_release(&gitee_json, (0, 5, 4), false, Source::Gitee).unwrap() else {
            panic!("应识别 Gitee 新版本");
        };
        assert_eq!(rel.version, "0.5.5");
        assert_eq!(rel.source, Source::Gitee);
        assert_eq!(rel.asset, "RustLeague-0.5.5.zip");
        assert_eq!(rel.size, 0);
        assert!(rel.zip);
    }

    #[test]
    fn source_preference_orders_github_and_gitee_fallback() {
        let cfg = Config::default();
        assert_eq!(cfg.gitee_repo, "loneliness-leads-to-illusion/RustLeague");
        assert_eq!(SourcePref::Auto.order(&cfg), vec![Source::GitHub, Source::Gitee]);
        assert_eq!(SourcePref::Gitee.order(&cfg), vec![Source::Gitee, Source::GitHub]);
        assert_eq!(SourcePref::GitHubOnly.order(&cfg), vec![Source::GitHub]);

        let no_gitee = Config { gitee_repo: String::new(), ..Config::default() };
        assert_eq!(SourcePref::Auto.order(&no_gitee), vec![Source::GitHub]);
    }

    #[test]
    fn only_allowed_hosts_https_and_strips_auth_on_cross_host_redirect() {
        assert!(split_url("http://api.github.com/x", false).is_err());
        assert!(split_url("https://evil.example/x", false).is_err());
        assert!(split_url("https://api.github.com/repos/a/b/releases?per_page=2", false).is_ok());
        assert!(split_url("https://gitee.com/api/v5/repos/a/b/releases", false).is_ok());
        assert!(allowed_host("release-assets.githubusercontent.com", false));
        assert!(allowed_host("foruda.gitee.com", false));
        // 仅允许 Gitee 下载跳转至公网 CDN，绝不允许内网/IP
        assert!(allowed_host("cdn.example.com", true));
        assert!(!allowed_host("127.0.0.1", true));
        assert!(!allowed_host("localhost", true));

        assert_eq!(host_header("api.github.com", 443), "api.github.com");
        assert_eq!(host_header("gitee.com", 8443), "gitee.com:8443");

        let hdrs = vec![("Accept".into(), "application/json".into()), ("Authorization".into(), "Bearer secret-tok".into())];
        assert_eq!(filter_redirect_headers(&hdrs, true).len(), 2);
        let stripped = filter_redirect_headers(&hdrs, false);
        assert_eq!(stripped.len(), 1);
        assert_eq!(stripped[0].0, "Accept");

        assert_eq!(
            resolve_location("https://github.com/a/b/releases/download/v1/x.zip", "https://objects.githubusercontent.com/y")
                .unwrap(),
            "https://objects.githubusercontent.com/y"
        );
        assert_eq!(
            resolve_location("https://gitee.com/a/b/releases/download/v1/x.zip", "/c/d").unwrap(),
            "https://gitee.com/c/d"
        );
    }

    #[test]
    fn extract_zip_exe_handles_stored_and_deflated_archives() {
        use std::io::Write;
        fn build_zip(name: &[u8], payload: &[u8], deflate: bool) -> Vec<u8> {
            let (method, data) = if deflate {
                let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                enc.write_all(payload).unwrap();
                (8u16, enc.finish().unwrap())
            } else {
                (0u16, payload.to_vec())
            };
            let mut out = Vec::new();
            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&data);
            let cd_off = out.len() as u32;
            // Central directory header
            out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(name);
            let cd_size = out.len() as u32 - cd_off;
            // EOCD
            out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&cd_size.to_le_bytes());
            out.extend_from_slice(&cd_off.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out
        }

        let mut fake_exe = vec![b'M', b'Z'];
        fake_exe.extend_from_slice(&[0x90; 2048]);
        for deflate in [false, true] {
            let z = build_zip(b"RustLeague-0.5.5/RustLeague.exe", &fake_exe, deflate);
            assert_eq!(extract_zip_exe(&z).unwrap(), fake_exe);
        }
        let missing = build_zip(b"README.md", b"hello", false);
        assert!(extract_zip_exe(&missing).is_err());
    }
}
