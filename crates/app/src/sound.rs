//! 轻量提示音与可选大厅 / 排位 BGM：零第三方音频依赖、空闲零占用、多声道软混音。
//! - 彻底摒弃单路 `PlaySoundW`（曾导致连点/切输出设备/并发播放时偶发静默无声或互相打断），
//!   改为纯标准 Windows `waveOut` 44.1kHz 立体声实时软混音引擎：
//!   - 最多 8 路提示音并发叠加 + 1 路独立循环 BGM，互不打断；
//!   - 每次从空闲唤醒时自动绑定系统当前默认播放设备（`WAVE_MAPPER`），遇到设备切换/热插拔错误码时自动记日志并重连；
//!   - 空闲、静音或进入对局时立刻 `waveOutReset` + `waveOutClose` 并阻塞休眠，0% CPU 且不占音频句柄；
//!   - BGM 支持 `%LOCALAPPDATA%\RustLeague\bgm\` 下的自定义 `.wav`（如 `lobby.wav` / `champ_select.wav`），无文件时回退极轻内置氛围循环。

#[cfg(any(target_os = "windows", test))]
use std::f32::consts::TAU;
#[cfg(any(target_os = "windows", test))]
use std::path::Path;
#[cfg(target_os = "windows")]
use std::sync::{OnceLock, mpsc};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// 找到对局（匹配成功）
    Ready,
    /// 轮到自己禁用或选择
    Turn,
    /// 锁定英雄或禁用确认
    Lock,
    /// 收到组队邀请
    Invite,
    /// 收到换楼层 / 换英雄 / 换位置交换请求
    Swap,
    /// 收到好友私聊消息
    Message,
    /// 轻点击反馈
    Click,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BgmScene {
    Off = 0,
    Lobby = 1,
    ChampSelect = 2,
}

impl BgmScene {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Lobby,
            2 => Self::ChampSelect,
            _ => Self::Off,
        }
    }
}

#[cfg(target_os = "windows")]
enum AudioCmd {
    Play(Sound),
    SetBgm(BgmScene),
    SilenceAll,
}

static MUTED: AtomicBool = AtomicBool::new(false);
static BGM_ON: AtomicBool = AtomicBool::new(false);
static BGM_WANTED: AtomicU8 = AtomicU8::new(0);
#[cfg(target_os = "windows")]
static AUDIO_TX: OnceLock<mpsc::Sender<AudioCmd>> = OnceLock::new();

#[cfg(any(target_os = "windows", test))]
const RATE: u32 = 44_100;
#[cfg(any(target_os = "windows", test))]
const MAX_VOICES: usize = 8;
#[cfg(any(target_os = "windows", test))]
const MAX_BGM_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(any(target_os = "windows", test))]
struct Clips {
    ready: Vec<i16>,
    turn: Vec<i16>,
    lock: Vec<i16>,
    invite: Vec<i16>,
    swap: Vec<i16>,
    message: Vec<i16>,
    click: Vec<i16>,
}

#[cfg(any(target_os = "windows", test))]
impl Clips {
    fn init() -> Self {
        Self {
            ready: synth_ready(),
            turn: synth_turn(),
            lock: synth_lock(),
            invite: synth_invite(),
            swap: synth_swap(),
            message: synth_message(),
            click: synth_click(),
        }
    }

    fn get(&self, sound: Sound) -> &[i16] {
        match sound {
            Sound::Ready => &self.ready,
            Sound::Turn => &self.turn,
            Sound::Lock => &self.lock,
            Sound::Invite => &self.invite,
            Sound::Swap => &self.swap,
            Sound::Message => &self.message,
            Sound::Click => &self.click,
        }
    }
}

pub fn load_muted() {
    MUTED.store(mute_file().exists(), Ordering::Relaxed);
}

pub fn load_bgm() {
    BGM_ON.store(bgm_file().exists(), Ordering::Relaxed);
}

pub fn muted() -> bool {
    MUTED.load(Ordering::Relaxed)
}

pub fn set_muted(on: bool) {
    MUTED.store(on, Ordering::Relaxed);
    if !cfg!(test) && !cfg!(feature = "shots") {
        let file = mute_file();
        let _ = if on { std::fs::write(file, "") } else { std::fs::remove_file(file) };
    }
    crate::diag::line(format_args!("设置：提示音{}", if on { "关闭" } else { "打开" }));
    #[cfg(target_os = "windows")]
    if on && let Some(tx) = AUDIO_TX.get() {
        let _ = tx.send(AudioCmd::SilenceAll);
    }
    refresh_bgm();
}

pub fn bgm_enabled() -> bool {
    BGM_ON.load(Ordering::Relaxed)
}

pub fn set_bgm_enabled(on: bool) {
    BGM_ON.store(on, Ordering::Relaxed);
    if !cfg!(test) && !cfg!(feature = "shots") {
        let file = bgm_file();
        let _ = if on { std::fs::write(file, "") } else { std::fs::remove_file(file) };
        if on {
            let _ = std::fs::create_dir_all(bgm_dir());
        }
    }
    crate::diag::line(format_args!("设置：背景音乐{}", if on { "开启" } else { "关闭" }));
    refresh_bgm();
}

pub fn bgm_dir() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::BGM_DIR)
}

fn mute_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::MUTE)
}

fn bgm_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::BGM_ENABLED)
}

/// 同步当前界面所处场景的 BGM（进入对局或静音时立刻停播）。
pub fn sync_bgm(scene: BgmScene) {
    BGM_WANTED.store(scene as u8, Ordering::Relaxed);
    refresh_bgm();
}

fn effective_bgm_scene() -> BgmScene {
    if muted() || !bgm_enabled() || cfg!(test) || cfg!(feature = "shots") {
        BgmScene::Off
    } else {
        BgmScene::from_u8(BGM_WANTED.load(Ordering::Relaxed))
    }
}

#[cfg(target_os = "windows")]
fn audio_tx() -> &'static mpsc::Sender<AudioCmd> {
    AUDIO_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<AudioCmd>();
        let _ = std::thread::Builder::new().name("audio-mixer".into()).spawn(move || mixer_worker(rx));
        tx
    })
}

fn refresh_bgm() {
    let target = effective_bgm_scene();
    #[cfg(target_os = "windows")]
    {
        if target == BgmScene::Off {
            if let Some(tx) = AUDIO_TX.get() {
                let _ = tx.send(AudioCmd::SetBgm(BgmScene::Off));
            }
            return;
        }
        let _ = audio_tx().send(AudioCmd::SetBgm(target));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
    }
}

/// 异步播一次提示音；静音、测试或截图模式下静默。多路并发混音，绝不与 BGM 或连点互相打断。
pub fn play(sound: Sound) {
    if muted() || cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = audio_tx().send(AudioCmd::Play(sound));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = sound;
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug)]
struct PcmAudio {
    sample_rate: u32,
    channels: u16,
    /// 交错排列的 16-bit signed PCM 采样
    samples: Vec<i16>,
}

/// 实时多声道软混音器（44.1kHz 16-bit 立体声），纯逻辑便于跨平台单测。
#[cfg(any(target_os = "windows", test))]
struct Mixer {
    clips: Clips,
    voices: Vec<(Sound, usize)>,
    bgm_scene: BgmScene,
    /// 已重采样为 44.1kHz 立体声交错 `[L, R, L, R, ...]` 的循环 BGM
    bgm: Option<Vec<i16>>,
    bgm_frame: usize,
}

#[cfg(any(target_os = "windows", test))]
impl Mixer {
    fn new() -> Self {
        Self { clips: Clips::init(), voices: Vec::with_capacity(MAX_VOICES), bgm_scene: BgmScene::Off, bgm: None, bgm_frame: 0 }
    }

    fn is_idle(&self) -> bool {
        self.voices.is_empty() && self.bgm.is_none()
    }

    fn trigger(&mut self, sound: Sound) {
        // 避免高频连点把声道占满：同类点击声只保留最新 2 路，其余队列满时淘汰最旧的一路
        if sound == Sound::Click
            && self.voices.iter().filter(|(s, _)| *s == Sound::Click).count() >= 2
            && let Some(idx) = self.voices.iter().position(|(s, _)| *s == Sound::Click)
        {
            self.voices.remove(idx);
        }
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push((sound, 0));
    }

    fn set_bgm(&mut self, scene: BgmScene, dir: &Path) {
        if scene == self.bgm_scene {
            return;
        }
        self.bgm_scene = scene;
        self.bgm_frame = 0;
        self.bgm = match scene {
            BgmScene::Off => None,
            _ => Some(to_stereo_44k(&load_bgm_audio(dir, scene))),
        };
    }

    fn clear_all(&mut self) {
        self.voices.clear();
        self.bgm_scene = BgmScene::Off;
        self.bgm = None;
        self.bgm_frame = 0;
    }

    /// 渲染一个立体声 16-bit PCM 字节块（4 字节 = 1 帧）。
    fn render_chunk(&mut self, out: &mut [u8]) {
        let frames = out.len() / 4;
        for f in 0..frames {
            let (mut left, mut right) = (0i32, 0i32);
            if let Some(track) = &self.bgm {
                let total_frames = track.len() / 2;
                if total_frames > 0 {
                    let base = (self.bgm_frame % total_frames) * 2;
                    left += i32::from(track[base]);
                    right += i32::from(track[base + 1]);
                    self.bgm_frame = (self.bgm_frame + 1) % total_frames;
                }
            }
            for (sound, pos) in &mut self.voices {
                let clip = self.clips.get(*sound);
                if *pos < clip.len() {
                    let s = i32::from(clip[*pos]);
                    left += s;
                    right += s;
                    *pos += 1;
                }
            }
            let l = left.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let r = right.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let off = f * 4;
            out[off..off + 2].copy_from_slice(&l.to_le_bytes());
            out[off + 2..off + 4].copy_from_slice(&r.to_le_bytes());
        }
        self.voices.retain(|(sound, pos)| *pos < self.clips.get(*sound).len());
    }
}

/// 将任意 8k..96k 单/双声道 16-bit PCM 转为 44.1kHz 立体声交错数组，便于与 SFX 无缝混音。
#[cfg(any(target_os = "windows", test))]
fn to_stereo_44k(pcm: &PcmAudio) -> Vec<i16> {
    let ch = usize::from(pcm.channels.max(1));
    let src_frames = pcm.samples.len() / ch;
    if src_frames == 0 {
        return Vec::new();
    }
    if pcm.sample_rate == RATE && ch == 2 {
        return pcm.samples.clone();
    }
    let dst_frames = ((src_frames as u64 * u64::from(RATE)) / u64::from(pcm.sample_rate.max(1))).max(1) as usize;
    let ratio = src_frames as f64 / dst_frames as f64;
    let mut out = Vec::with_capacity(dst_frames * 2);
    for i in 0..dst_frames {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(src_frames - 1);
        let next = (idx + 1).min(src_frames - 1);
        let frac = (pos - idx as f64) as f32;
        let sample = |frame: usize, c: usize| -> f32 {
            let cc = c.min(ch - 1);
            f32::from(pcm.samples[frame * ch + cc])
        };
        let l = sample(idx, 0) * (1.0 - frac) + sample(next, 0) * frac;
        let r = if ch >= 2 { sample(idx, 1) * (1.0 - frac) + sample(next, 1) * frac } else { l };
        out.push(l.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16);
        out.push(r.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16);
    }
    out
}

/// 按场景在 `%LOCALAPPDATA%\RustLeague\bgm\` 查找用户自定义 `.wav`。
#[cfg(any(target_os = "windows", test))]
fn find_custom_bgm(dir: &Path, scene: BgmScene) -> Option<PathBuf> {
    let names: &[&str] = match scene {
        BgmScene::Off => return None,
        BgmScene::ChampSelect => &["champ_select.wav", "ranked.wav", "lobby.wav"],
        BgmScene::Lobby => &["lobby.wav", "bgm.wav"],
    };
    names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// 解析标准 16-bit PCM RIFF WAVE（兼容包含 `LIST`/`JUNK`/`fact` 等扩展块的自定义 `.wav`）。
#[cfg(any(target_os = "windows", test))]
fn parse_pcm_wav(raw: &[u8]) -> Option<PcmAudio> {
    if raw.len() < 44 || &raw[0..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u32)> = None;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= raw.len() {
        let id = &raw[pos..pos + 4];
        let size = u32::from_le_bytes([raw[pos + 4], raw[pos + 5], raw[pos + 6], raw[pos + 7]]) as usize;
        pos += 8;
        if pos + size > raw.len() {
            break;
        }
        let chunk = &raw[pos..pos + size];
        if id == b"fmt " && chunk.len() >= 16 {
            let tag = u16::from_le_bytes([chunk[0], chunk[1]]);
            let channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            let rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let bits = u16::from_le_bytes([chunk[14], chunk[15]]);
            if tag == 1 && (1..=2).contains(&channels) && (8_000..=96_000).contains(&rate) && bits == 16 {
                fmt = Some((channels, rate));
            }
        } else if id == b"data" && !chunk.is_empty() {
            data = Some(chunk);
        }
        pos += size + (size & 1);
    }
    let ((channels, sample_rate), payload) = (fmt?, data?);
    let align = usize::from(channels) * 2;
    let usable = payload.len() - (payload.len() % align);
    if usable == 0 {
        return None;
    }
    let samples = payload[..usable].as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c)).collect();
    Some(PcmAudio { sample_rate, channels, samples })
}

#[cfg(any(target_os = "windows", test))]
fn load_bgm_audio(dir: &Path, scene: BgmScene) -> PcmAudio {
    if let Some(path) = find_custom_bgm(dir, scene)
        && std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_BGM_FILE_BYTES)
        && let Ok(raw) = std::fs::read(&path)
        && let Some(pcm) = parse_pcm_wav(&raw)
    {
        return pcm;
    }
    synth_ambient(scene)
}

/// 内置无缝循环极轻深海暗金氛围循环（无自定义 wav 时使用），所有频率取整数周期确保首尾零咔哒。
#[cfg(any(target_os = "windows", test))]
fn synth_ambient(scene: BgmScene) -> PcmAudio {
    const SECONDS: usize = 8;
    let len = RATE as usize * SECONDS;
    // 取 8 秒内的精确整数周期频率（k / 8 Hz），保证 0 到 SECONDS 首尾相位完全连续
    let chord: &[(f32, f32)] = match scene {
        BgmScene::ChampSelect => &[(73.5, 0.042), (110.25, 0.030), (147.0, 0.022), (174.5, 0.014), (220.5, 0.010)],
        _ => &[(73.5, 0.036), (110.25, 0.028), (147.0, 0.020), (165.0, 0.014), (220.5, 0.009)],
    };
    let pulse_hz = if scene == BgmScene::ChampSelect { 0.5 } else { 0.25 };
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / RATE as f32;
        let swell = 0.78 + 0.22 * (TAU * pulse_hz * t).sin();
        let mut s = 0.0f32;
        for &(freq, amp) in chord {
            s += (TAU * freq * t).sin() * amp;
        }
        samples.push(((s * swell).clamp(-0.9, 0.9) * i16::MAX as f32) as i16);
    }
    PcmAudio { sample_rate: RATE, channels: 1, samples }
}

#[cfg(target_os = "windows")]
fn mixer_worker(rx: mpsc::Receiver<AudioCmd>) {
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose, waveOutOpen,
        waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
    };

    const SLOTS: usize = 3;
    // 40ms/块：既保证提示音低延迟响应，又让 BGM 流畅不卡顿
    const CHUNK_FRAMES: usize = (RATE as usize) * 40 / 1000;
    const CHUNK_BYTES: usize = CHUNK_FRAMES * 4;

    let mut mixer = Mixer::new();
    let dir = bgm_dir();
    let fmt = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut last_err_log: Option<Instant> = None;

    let apply_cmd = |mixer: &mut Mixer, cmd: AudioCmd| -> bool {
        match cmd {
            AudioCmd::Play(sound) => {
                if !muted() {
                    mixer.trigger(sound);
                }
                false
            }
            AudioCmd::SetBgm(scene) => {
                mixer.set_bgm(scene, &dir);
                scene == BgmScene::Off && mixer.is_idle()
            }
            AudioCmd::SilenceAll => {
                mixer.clear_all();
                true
            }
        }
    };

    loop {
        if mixer.is_idle() {
            match rx.recv() {
                Ok(cmd) => {
                    let _ = apply_cmd(&mut mixer, cmd);
                    while let Ok(more) = rx.try_recv() {
                        let _ = apply_cmd(&mut mixer, more);
                    }
                    if mixer.is_idle() {
                        continue;
                    }
                }
                Err(_) => break,
            }
        }

        let mut hwo = HWAVEOUT::default();
        let rc = unsafe { waveOutOpen(Some(&mut hwo), WAVE_MAPPER, &fmt, None, None, CALLBACK_NULL) };
        if rc != 0 {
            if last_err_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
                last_err_log = Some(Instant::now());
                crate::diag::line(format_args!("音频设备打开失败：waveOutOpen={rc}"));
            }
            // 无可用音频设备时清理一次性提示音，短暂退避后若仍有 BGM 再重试，避免空转
            mixer.voices.clear();
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }

        let mut bufs: [Vec<u8>; SLOTS] = std::array::from_fn(|_| vec![0u8; CHUNK_BYTES]);
        let mut hdrs = [WAVEHDR::default(); SLOTS];
        let mut prepared = [false; SLOTS];
        let mut device_failed = false;

        let submit = |slot: usize,
                      hwo: HWAVEOUT,
                      mixer: &mut Mixer,
                      bufs: &mut [Vec<u8>; SLOTS],
                      hdrs: &mut [WAVEHDR; SLOTS],
                      prepared: &mut [bool; SLOTS]|
         -> Result<(), u32> {
            if prepared[slot] {
                unsafe {
                    let _ = waveOutUnprepareHeader(hwo, &mut hdrs[slot], size_of::<WAVEHDR>() as u32);
                }
                prepared[slot] = false;
            }
            mixer.render_chunk(&mut bufs[slot]);
            hdrs[slot] = WAVEHDR {
                lpData: windows::core::PSTR(bufs[slot].as_mut_ptr()),
                dwBufferLength: bufs[slot].len() as u32,
                ..Default::default()
            };
            let p_rc = unsafe { waveOutPrepareHeader(hwo, &mut hdrs[slot], size_of::<WAVEHDR>() as u32) };
            if p_rc != 0 {
                return Err(p_rc);
            }
            prepared[slot] = true;
            let w_rc = unsafe { waveOutWrite(hwo, &mut hdrs[slot], size_of::<WAVEHDR>() as u32) };
            if w_rc != 0 {
                return Err(w_rc);
            }
            Ok(())
        };

        for slot in 0..SLOTS {
            if let Err(err) = submit(slot, hwo, &mut mixer, &mut bufs, &mut hdrs, &mut prepared) {
                crate::diag::line(format_args!("音频写入失败：code={err}，重新绑定默认设备"));
                device_failed = true;
                break;
            }
        }

        let mut idle_drain = 0u8;
        let mut immediate_stop = false;
        while !device_failed {
            match rx.recv_timeout(Duration::from_millis(12)) {
                Ok(cmd) => {
                    if apply_cmd(&mut mixer, cmd) {
                        immediate_stop = true;
                        break;
                    }
                    while let Ok(more) = rx.try_recv() {
                        if apply_cmd(&mut mixer, more) {
                            immediate_stop = true;
                            break;
                        }
                    }
                    if immediate_stop {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    mixer.clear_all();
                    immediate_stop = true;
                    break;
                }
            }

            let mut any_in_flight = false;
            for slot in 0..SLOTS {
                if !prepared[slot] {
                    continue;
                }
                if (hdrs[slot].dwFlags & WHDR_DONE) != 0 {
                    if mixer.is_idle() {
                        unsafe {
                            let _ = waveOutUnprepareHeader(hwo, &mut hdrs[slot], size_of::<WAVEHDR>() as u32);
                        }
                        prepared[slot] = false;
                    } else if let Err(err) = submit(slot, hwo, &mut mixer, &mut bufs, &mut hdrs, &mut prepared) {
                        crate::diag::line(format_args!("音频输出中断：code={err}，重新绑定默认设备"));
                        device_failed = true;
                        break;
                    } else {
                        any_in_flight = true;
                    }
                } else {
                    any_in_flight = true;
                }
            }
            if mixer.is_idle() && !any_in_flight {
                idle_drain += 1;
                if idle_drain >= 2 {
                    break;
                }
            } else {
                idle_drain = 0;
            }
        }

        unsafe {
            if immediate_stop || device_failed {
                let _ = waveOutReset(hwo);
            }
            for slot in 0..SLOTS {
                if prepared[slot] {
                    let _ = waveOutUnprepareHeader(hwo, &mut hdrs[slot], size_of::<WAVEHDR>() as u32);
                }
            }
            let _ = waveOutClose(hwo);
        }
        if device_failed {
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn mix(total_ms: usize, notes: &[(f32, f32, f32, f32, f32)]) -> Vec<i16> {
    let len = RATE as usize * total_ms / 1000;
    let mut buf = vec![0.0f32; len];
    for &(start_ms, dur_ms, freq, decay, amp) in notes {
        let start = (RATE as f32 * start_ms / 1000.0) as usize;
        let count = (RATE as f32 * dur_ms / 1000.0) as usize;
        let attack = (RATE as f32 * 0.006).max(1.0);
        for i in 0..count {
            let idx = start + i;
            if idx >= len {
                break;
            }
            let t = i as f32 / RATE as f32;
            let env = ((i as f32 / attack).min(1.0)) * (-decay * t).exp();
            // 基频 + 柔和的二倍泛音，克制不刺耳
            let wave = (TAU * freq * t).sin() + 0.22 * (TAU * freq * 2.0 * t).sin();
            buf[idx] += wave * env * amp;
        }
    }
    buf.into_iter().map(|v| (v.clamp(-0.95, 0.95) * i16::MAX as f32) as i16).collect()
}

/// 匹配成功：沉稳明亮的上升五度与高音泛音，切出窗口也能一眼听出。
#[cfg(any(target_os = "windows", test))]
fn synth_ready() -> Vec<i16> {
    mix(480, &[(0.0, 220.0, 587.33, 10.0, 0.34), (110.0, 360.0, 880.0, 7.5, 0.38), (110.0, 340.0, 1174.66, 11.0, 0.14)])
}

/// 轮到自己禁用或选择：清脆单音提醒。
#[cfg(any(target_os = "windows", test))]
fn synth_turn() -> Vec<i16> {
    mix(230, &[(0.0, 220.0, 659.25, 13.0, 0.28), (0.0, 180.0, 987.77, 16.0, 0.12)])
}

/// 锁定 / 禁用确认：厚实落定感。
#[cfg(any(target_os = "windows", test))]
fn synth_lock() -> Vec<i16> {
    mix(190, &[(0.0, 110.0, 392.0, 18.0, 0.28), (45.0, 145.0, 587.33, 15.0, 0.24)])
}

/// 组队邀请：轻柔双音。
#[cfg(any(target_os = "windows", test))]
fn synth_invite() -> Vec<i16> {
    mix(250, &[(0.0, 110.0, 783.99, 16.0, 0.24), (95.0, 155.0, 1046.5, 14.0, 0.24)])
}

/// 收到换楼层 / 换英雄 / 换位置请求：明快柔和的上升三度双音。
#[cfg(any(target_os = "windows", test))]
fn synth_swap() -> Vec<i16> {
    mix(220, &[(0.0, 100.0, 659.25, 18.0, 0.22), (80.0, 140.0, 830.61, 15.0, 0.24)])
}

/// 收到好友私聊消息：温润克制的单点短音。
#[cfg(any(target_os = "windows", test))]
fn synth_message() -> Vec<i16> {
    mix(160, &[(0.0, 150.0, 739.99, 20.0, 0.20), (25.0, 130.0, 987.77, 22.0, 0.12)])
}

/// 界面轻点击：极短低音量木质轻响，不吵耳。
#[cfg(any(target_os = "windows", test))]
fn synth_click() -> Vec<i16> {
    let len = RATE as usize * 28 / 1000;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / RATE as f32;
        let env = ((i as f32 / 48.0).min(1.0)) * (-110.0 * t).exp();
        let freq = 860.0 - 260.0 * (i as f32 / len as f32);
        let sample = (TAU * freq * t).sin() * env * 0.13;
        out.push((sample.clamp(-0.95, 0.95) * i16::MAX as f32) as i16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polyphonic_mixer_combines_sfx_and_bgm_without_interrupting_and_returns_idle() {
        let mut mixer = Mixer::new();
        assert!(mixer.is_idle());
        let empty = std::env::temp_dir().join(format!("rustleague-bgm-empty-{}", std::process::id()));
        mixer.set_bgm(BgmScene::Lobby, &empty);
        mixer.trigger(Sound::Ready);
        mixer.trigger(Sound::Click);
        assert!(!mixer.is_idle());
        assert_eq!(mixer.voices.len(), 2);

        let mut buf = vec![0u8; 4096];
        mixer.render_chunk(&mut buf);
        assert!(buf.iter().any(|&b| b != 0), "混音输出不应全零");

        // 停止 BGM 后继续渲染完 SFX，混音器应自动回到空闲态
        mixer.set_bgm(BgmScene::Off, &empty);
        for _ in 0..40 {
            mixer.render_chunk(&mut buf);
        }
        assert!(mixer.is_idle());

        mixer.set_bgm(BgmScene::ChampSelect, &empty);
        mixer.trigger(Sound::Turn);
        mixer.clear_all();
        assert!(mixer.is_idle());
    }

    #[test]
    fn custom_wav_parser_handles_extra_chunks_resampling_and_scene_fallback() {
        // 构造含 JUNK 扩展块的 22050Hz 立体声 16-bit WAV
        let mut raw = Vec::new();
        raw.extend_from_slice(b"RIFF");
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(b"WAVE");
        raw.extend_from_slice(b"JUNK");
        raw.extend_from_slice(&4u32.to_le_bytes());
        raw.extend_from_slice(&[0u8; 4]);
        raw.extend_from_slice(b"fmt ");
        raw.extend_from_slice(&16u32.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes()); // PCM
        raw.extend_from_slice(&2u16.to_le_bytes()); // stereo
        raw.extend_from_slice(&22_050u32.to_le_bytes());
        raw.extend_from_slice(&(22_050u32 * 4).to_le_bytes());
        raw.extend_from_slice(&4u16.to_le_bytes());
        raw.extend_from_slice(&16u16.to_le_bytes());
        raw.extend_from_slice(b"data");
        raw.extend_from_slice(&8u32.to_le_bytes());
        raw.extend_from_slice(&[100, 0, 200, 0, 100, 0, 200, 0]);

        let parsed = parse_pcm_wav(&raw).expect("应解析成功");
        assert_eq!(parsed.sample_rate, 22_050);
        assert_eq!(parsed.channels, 2);
        assert_eq!(parsed.samples.len(), 4);
        let resampled = to_stereo_44k(&parsed);
        assert_eq!(resampled.len(), 8, "22050Hz -> 44100Hz 立体声帧数应翻倍");

        let dir = std::env::temp_dir().join(format!("rustleague-bgm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lobby.wav"), &raw).unwrap();
        assert_eq!(find_custom_bgm(&dir, BgmScene::Lobby), Some(dir.join("lobby.wav")));
        assert_eq!(find_custom_bgm(&dir, BgmScene::ChampSelect), Some(dir.join("lobby.wav")));
        std::fs::write(dir.join("champ_select.wav"), &raw).unwrap();
        assert_eq!(find_custom_bgm(&dir, BgmScene::ChampSelect), Some(dir.join("champ_select.wav")));
        std::fs::remove_dir_all(&dir).unwrap();

        let ambient = synth_ambient(BgmScene::Lobby);
        assert_eq!(ambient.sample_rate, RATE);
        assert_eq!(ambient.channels, 1);
        assert!(!ambient.samples.is_empty());
    }
}
