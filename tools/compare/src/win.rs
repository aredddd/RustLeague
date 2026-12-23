//! Windows 上的实际测量。进程只看名字和编号，不打开任何进程。

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use compare::{
    counters::{self, Proc},
    frames::{self, Source},
    plan::{self, Action, Side},
    report::{self, About, Segment},
};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW},
        System::{
            Console::SetConsoleOutputCP,
            Diagnostics::{Debug::Beep, ToolHelp::*},
            Performance::*,
            Power::*,
            SystemInformation::{GetLocalTime, GetTickCount},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON},
            Shell::{IsUserAnAdmin, ShellExecuteW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const TOOL: &str = "PresentMon-2.6.1-x64.exe";
const TOOL_SHA256: &str = "809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a";
const SESSION: &str = "RustLeagueCompare";

pub fn main() {
    unsafe {
        let _ = SetConsoleOutputCP(65001);
        if !IsUserAnAdmin().as_bool() {
            // 采帧需要管理员权限，走系统自己的确认框
            let me = std::env::current_exe().unwrap_or_default();
            let done =
                ShellExecuteW(None, w!("runas"), &HSTRING::from(me.as_path()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            if done.0 as usize <= 32 {
                println!("需要管理员权限才能采帧。");
                pause("按回车关闭");
            }
            return;
        }
        // 测的几分钟里别熄屏
        SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
    }
    if let Err(e) = run() {
        println!("\n停下了：{e:#}");
    }
    pause("按回车关闭");
}

fn run() -> Result<()> {
    let home = std::env::current_exe()?.parent().context("找不到程序所在的文件夹")?.to_path_buf();
    let tool = home.join(TOOL);
    let bytes = std::fs::read(&tool).with_context(|| format!("缺少 {TOOL}，请先把压缩包整个解压"))?;
    let hash: String = ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect();
    ensure!(hash == TOOL_SHA256, "{TOOL} 的校验值不对，没有运行它");
    drop(bytes);
    no_game()?;

    let clock = Clock::new();
    let t = unsafe { GetLocalTime() };
    let out = home.join(format!("结果-{}{:02}{:02}-{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute));
    std::fs::create_dir_all(&out)?;
    let mut about = About {
        when: format!("{}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute),
        screen: screen(),
        cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
        battery: on_battery(),
        tool: "帧数据由 Intel PresentMon 2.6.1 采集，占用来自 Windows 性能计数器。".into(),
        ..About::default()
    };
    println!("两边窗口请开成差不多大。约 10 分钟，随时可以关掉，测完的部分会留下。");
    if about.battery {
        println!("建议先插上电源。");
    }

    let blocks = plan::blocks();
    let mut all = vec![];
    for (i, block) in blocks.iter().enumerate() {
        println!("\n[{}/{}] {}", i + 1, blocks.len(), block.side.label());
        let done = measure(block, &tool, &out, &clock, &mut about, &mut all);
        if !all.is_empty() {
            std::fs::write(out.join("数据.csv"), report::csv(&all))?;
            std::fs::write(out.join("结果.html"), report::html(&about, &all))?;
        }
        done?;
    }
    println!("\n测完了：{}", out.display());
    // 让资源管理器去开，浏览器就不会带着管理员权限
    let _ = Command::new("explorer.exe").arg(out.join("结果.html")).spawn();
    Ok(())
}

/// 一段里记下来的东西，帧数据等 PresentMon 停了再配。
struct Taken {
    action: Action,
    span: (f64, f64),
    inputs: Vec<f64>,
    ui: Option<report::Load>,
    backend: Option<report::Load>,
}

fn measure(block: &plan::Block, tool: &Path, out: &Path, clock: &Clock, about: &mut About, all: &mut Vec<Segment>) -> Result<()> {
    let side = block.side;
    let other = if side == Side::Ours { Side::Official } else { Side::Ours };
    let place = if block.grid_first { "留在自定义房间选人" } else { "停在大厅" };
    let mut asked = false;
    let names = loop {
        pause(&format!("只开着 {}，{place}，按回车", side.label()));
        no_game()?;
        let names = running()?;
        if !names.iter().any(|n| side.owns(n)) {
            println!("没找到 {}。", side.label());
        } else if names.iter().any(|n| other.owns(n)) && !asked {
            println!("{} 还开着，关掉再按回车；关不掉就直接按回车。", other.label());
            asked = true;
        } else {
            if names.iter().any(|n| other.owns(n)) {
                about.notes.push(format!("第 {} 轮测 {} 时，{} 还开着。", block.round, side.label(), other.label()));
            }
            break names;
        }
    };

    let raw = out.join("raw.csv");
    let mut watch = Watch::start(tool, &raw, names.iter().filter(|n| side.owns(n)))?;
    let lobby = [Action::Idle, Action::Tabs, Action::Modes, Action::Friends];
    let mut taken = vec![];
    let mut todo = || -> Result<()> {
        if block.grid_first {
            taken.extend(grid(side, clock, false)?);
            pause("退出自定义房间，回到大厅，按回车");
        }
        for action in lobby {
            taken.push(segment(side, action, clock)?);
        }
        if !block.grid_first {
            taken.extend(grid(side, clock, true)?);
        }
        Ok(())
    };
    let done = todo();
    let alive = watch.stop();
    let text = std::fs::read_to_string(&raw);
    let _ = std::fs::remove_file(&raw);
    let frames = match text.map_err(Into::into).and_then(|t| frames::parse(&t, clock.frequency)) {
        Ok(frames) => frames,
        Err(e) => {
            about.notes.push(format!("第 {} 轮 {} 的帧没采到：{e}", block.round, side.label()));
            vec![]
        }
    };
    if !alive {
        about.notes.push(format!("第 {} 轮 {} 采帧工具中途退出，帧数据不全。", block.round, side.label()));
    }
    for t in taken {
        let enough = |found: &(Vec<f64>, String)| found.0.len() >= 10;
        let window = frames::pick(&frames, t.span, |n| side.owns(n)).filter(enough);
        let picked = window.map(|f| (Source::Window, f)).or_else(|| {
            let desk = frames::pick(&frames, t.span, |n| n.eq_ignore_ascii_case("dwm"));
            desk.filter(enough).map(|f| (Source::Desktop, f))
        });
        let frames = picked.map(|(source, (at, mode))| (source, mode, frames::sample(&at, &t.inputs, t.span, t.action.clicks())));
        all.push(Segment { round: block.round, side, action: t.action, ui: t.ui, backend: t.backend, frames });
    }
    done
}

fn grid(side: Side, clock: &Clock, ask: bool) -> Result<Option<Taken>> {
    if ask && pause("进自定义房间开始选人，看到英雄格子后按回车（s 跳过）").eq_ignore_ascii_case("s") {
        return Ok(None);
    }
    let taken = segment(side, Action::Grid, clock)?;
    println!("  别锁英雄，倒计时结束前退出房间");
    Ok(Some(taken))
}

fn segment(side: Side, action: Action, clock: &Clock) -> Result<Taken> {
    no_game()?;
    print!("  {}：{}", action.label(), action.cue());
    for n in (1..=4).rev() {
        print!(" {n}");
        std::io::stdout().flush()?;
        std::thread::sleep(Duration::from_secs(1));
    }
    let mut counters = Counters::open()?;
    print!(" 开始");
    std::io::stdout().flush()?;
    beep(880, 150);
    counters.collect()?;

    // 只问系统“最后一次输入是什么时候”和左键是否按下，不装钩子
    let start = clock.now();
    let end = start + action.seconds() as f64 * 1000.;
    let (mut inputs, mut last, mut down, mut checked) = (vec![], last_input(), left_down(), start);
    let mut game = Ok(());
    while clock.now() < end && game.is_ok() {
        std::thread::sleep(Duration::from_millis(2));
        let now = clock.now();
        if action.clicks() {
            let held = left_down();
            if held && !down {
                inputs.push(now);
            }
            down = held;
        } else {
            let tick = last_input();
            if tick != last {
                inputs.push(now - unsafe { GetTickCount() }.wrapping_sub(tick).min(50) as f64);
                last = tick;
            }
        }
        if now - checked > 1000. {
            checked = now;
            game = no_game();
        }
    }
    let span = (start, clock.now());
    let measured = counters.collect().and_then(|_| counters.read());
    beep(520, 250);
    println!("，结束");
    game?;
    let (procs, engines) = measured?;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    Ok(Taken {
        action,
        span,
        inputs,
        ui: counters::load(&procs, &engines, cores, |n| side.owns(n)),
        backend: counters::load(&procs, &engines, cores, plan::backend),
    })
}

// ---- PresentMon ----

struct Watch {
    child: Child,
    tool: PathBuf,
}

impl Watch {
    fn start<'a>(tool: &Path, raw: &Path, names: impl Iterator<Item = &'a String>) -> Result<Self> {
        let mut names: Vec<String> = names.map(|n| format!("{n}.exe")).chain(["dwm.exe".into()]).collect();
        names.sort();
        names.dedup();
        let mut cmd = Command::new(tool);
        for name in names {
            cmd.arg("--process_name").arg(name);
        }
        let mut child = cmd
            .arg("--output_file")
            .arg(raw)
            .args(["--qpc_time", "--no_console_stats", "--stop_existing_session", "--session_name", SESSION])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("PresentMon 没能启动")?;
        std::thread::sleep(Duration::from_millis(1500));
        if let Some(status) = child.try_wait()? {
            bail!("PresentMon 一启动就退出了（{status}）");
        }
        Ok(Self { child, tool: tool.into() })
    }

    /// 让它自己收尾写完文件。返回它是不是一直活到现在。
    fn stop(&mut self) -> bool {
        let alive = matches!(self.child.try_wait(), Ok(None));
        let _ = Command::new(&self.tool)
            .args(["--terminate_existing_session", "--session_name", SESSION])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        for _ in 0..50 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return alive;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        alive
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.stop();
        }
    }
}

// ---- 性能计数器 ----

/// 实例名和数值
type Rows = Vec<(String, f64)>;

struct Counters {
    query: PDH_HQUERY,
    pid: PDH_HCOUNTER,
    cpu: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    gpu: Option<PDH_HCOUNTER>,
}

impl Counters {
    fn open() -> Result<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            let code = PdhOpenQueryW(PCWSTR::null(), 0, &mut query);
            ensure!(code == 0, "性能计数器打不开（{code:#x}）");
            let add = |path: PCWSTR| {
                let mut counter = PDH_HCOUNTER::default();
                match PdhAddEnglishCounterW(query, path, 0, &mut counter) {
                    0 => Ok(counter),
                    code => Err(anyhow::anyhow!("性能计数器不可用（{code:#x}）")),
                }
            };
            let all = (|| {
                Ok(Self {
                    query,
                    pid: add(w!(r"\Process(*)\ID Process"))?,
                    cpu: add(w!(r"\Process(*)\% Processor Time"))?,
                    memory: add(w!(r"\Process(*)\Working Set - Private"))?,
                    gpu: add(w!(r"\GPU Engine(*)\Utilization Percentage")).ok(),
                })
            })();
            if all.is_err() {
                PdhCloseQuery(query);
            }
            all
        }
    }

    fn collect(&mut self) -> Result<()> {
        let code = unsafe { PdhCollectQueryData(self.query) };
        ensure!(code == 0, "性能计数器读不出来（{code:#x}）");
        Ok(())
    }

    /// 两次 collect 之间的平均值。
    fn read(&self) -> Result<(Vec<Proc>, Rows)> {
        let (pid, cpu, memory) = (rows(self.pid)?, rows(self.cpu)?, rows(self.memory)?);
        // 同一次采样里三张表的顺序一致；对不上就不猜
        let same = |other: &[(String, f64)]| other.len() == pid.len() && other.iter().zip(&pid).all(|(a, b)| a.0 == b.0);
        ensure!(same(&cpu) && same(&memory), "进程计数器前后对不上");
        let procs = pid
            .iter()
            .zip(cpu.iter().zip(&memory))
            .map(|(p, (c, m))| Proc { pid: p.1 as u32, name: p.0.clone(), cpu: c.1, memory: m.1 })
            .collect();
        Ok((procs, self.gpu.and_then(|g| rows(g).ok()).unwrap_or_default()))
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn rows(counter: PDH_HCOUNTER) -> Result<Rows> {
    // 0x8000 是 PDH_FMT_NOCAP100，不封顶：多线程进程会超过 100
    let format = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
    let (mut size, mut count) = (0, 0);
    unsafe {
        let code = PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None);
        ensure!(code == PDH_MORE_DATA, "性能计数器没有数据（{code:#x}）");
        // 按 8 字节对齐，名字也写在这块里
        let mut buffer = vec![0u64; size as usize / 8 + 1];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let code = PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items));
        ensure!(code == 0, "性能计数器读取失败（{code:#x}）");
        std::slice::from_raw_parts(items, count as usize)
            .iter()
            .map(|item| {
                // 刚出现的进程还没有平均值，按 0 算
                let value = if item.FmtValue.CStatus <= 1 { item.FmtValue.Anonymous.doubleValue } else { 0. };
                Ok((item.szName.to_string()?, value))
            })
            .collect()
    }
}

// ---- 小东西 ----

struct Clock {
    frequency: f64,
}

impl Clock {
    fn new() -> Self {
        let mut f = 1;
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        Self { frequency: f as f64 }
    }

    /// 毫秒，和帧数据用同一个时钟。
    fn now(&self) -> f64 {
        let mut t = 0;
        let _ = unsafe { QueryPerformanceCounter(&mut t) };
        t as f64 * 1000. / self.frequency
    }
}

/// 正在运行的进程名，不带 .exe。
fn running() -> Result<Vec<String>> {
    let mut names = vec![];
    unsafe {
        let shot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(shot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            let cut = name.len().saturating_sub(4);
            let exe = name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".exe");
            names.push(if exe { name[..cut].to_string() } else { name });
            more = Process32NextW(shot, &mut entry).is_ok();
        }
        let _ = CloseHandle(shot);
    }
    Ok(names)
}

fn no_game() -> Result<()> {
    ensure!(!running()?.iter().any(|n| plan::in_game(n)), "对局开着，不测。打完再来");
    Ok(())
}

fn last_input() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

fn left_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 }
}

fn on_battery() -> bool {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.ACLineStatus == 0
}

fn screen() -> String {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    match unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
        true => format!("{}×{} {}Hz", mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency),
        false => "屏幕参数没读到".into(),
    }
}

fn beep(tone: u32, ms: u32) {
    // 声音放到别的线程，不占用测量时间
    std::thread::spawn(move || unsafe {
        let _ = Beep(tone, ms);
    });
}

fn pause(text: &str) -> String {
    print!("{text} ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().to_string()
}
