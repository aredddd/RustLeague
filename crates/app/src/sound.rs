//! 轻量提示音：纯代码合成短促克制的 PCM 波形，零外部音频依赖、空闲零占用。
//! Windows 直接调用系统自带的 `PlaySoundW` 异步播放，遵循系统音量合成器。

#[cfg(any(target_os = "windows", test))]
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "windows")]
use std::sync::{OnceLock, mpsc};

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

static MUTED: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static AUDIO_TX: OnceLock<mpsc::SyncSender<Sound>> = OnceLock::new();

#[cfg(any(target_os = "windows", test))]
struct Clips {
    ready: Vec<u16>,
    turn: Vec<u16>,
    lock: Vec<u16>,
    invite: Vec<u16>,
    swap: Vec<u16>,
    message: Vec<u16>,
    click: Vec<u16>,
}

#[cfg(any(target_os = "windows", test))]
impl Clips {
    fn init() -> Self {
        Self {
            ready: wav(&synth_ready()),
            turn: wav(&synth_turn()),
            lock: wav(&synth_lock()),
            invite: wav(&synth_invite()),
            swap: wav(&synth_swap()),
            message: wav(&synth_message()),
            click: wav(&synth_click()),
        }
    }

    fn get(&self, sound: Sound) -> &[u16] {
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

pub fn muted() -> bool {
    MUTED.load(Ordering::Relaxed)
}

pub fn set_muted(on: bool) {
    MUTED.store(on, Ordering::Relaxed);
    let file = mute_file();
    let _ = if on { std::fs::write(file, "") } else { std::fs::remove_file(file) };
    crate::diag::line(format_args!("设置：提示音{}", if on { "关闭" } else { "打开" }));
}

fn mute_file() -> std::path::PathBuf {
    crate::diag::path().with_file_name(crate::diag::MUTE)
}

/// 异步播一次提示音；静音、测试或截图模式下静默。
pub fn play(sound: Sound) {
    if muted() || cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        // 放单条常驻音频线程调用 PlaySoundW，避免首次初始化 winmm/WASAPI 时在界面主线程卡顿
        let tx = AUDIO_TX.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Sound>(4);
            let _ = std::thread::Builder::new().name("sound".into()).spawn(move || {
                use windows::{
                    Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
                    core::PCWSTR,
                };
                let clips = Clips::init();
                while let Ok(next) = rx.recv() {
                    let clip = clips.get(next);
                    unsafe {
                        let _ = PlaySoundW(PCWSTR(clip.as_ptr()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
                    }
                }
            });
            tx
        });
        let _ = tx.try_send(sound);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = sound;
    }
}

#[cfg(any(target_os = "windows", test))]
const RATE: u32 = 22_050;

/// 封装为标准 16-bit 单声道 RIFF WAVE，按 `u16` 对齐供 `PlaySoundW` 直接读取。
#[cfg(any(target_os = "windows", test))]
fn wav(samples: &[i16]) -> Vec<u16> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&riff_size.to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect()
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
        let env = ((i as f32 / 24.0).min(1.0)) * (-110.0 * t).exp();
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
    fn every_sound_generates_a_valid_wav_header() {
        let clips = Clips::init();
        for sound in [Sound::Ready, Sound::Turn, Sound::Lock, Sound::Invite, Sound::Swap, Sound::Message, Sound::Click] {
            let words = clips.get(sound);
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert!(bytes.len() > 44);
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..12], b"WAVE");
            assert_eq!(&bytes[36..40], b"data");
            let payload = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize;
            assert_eq!(payload + 44, bytes.len());
        }
    }
}
