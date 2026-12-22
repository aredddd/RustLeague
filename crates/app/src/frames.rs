//! 帧耗时探针：最外层视图开始渲染时记下时刻，最后一个元素画完时算出整帧耗时。
//!
//! 平时只在偏慢时写一行日志；测量程序打开收集后可以取到每一帧。

use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use gpui::{IntoElement, Styled, canvas};

use crate::diag;

/// 超过两帧（60 赫兹）就算看得见的卡顿。
const SLOW: Duration = Duration::from_millis(34);
/// 倒计时每秒画 15 次，隔这么久没画就是停住了。
const STALL: Duration = Duration::from_millis(300);

thread_local! {
    static START: Cell<Option<Instant>> = const { Cell::new(None) };
    static MOVING: Cell<Option<Instant>> = const { Cell::new(None) };
    static DRAWS: RefCell<Option<Vec<Duration>>> = const { RefCell::new(None) };
    static SPAN: Cell<Span> = const { Cell::new(Span { frames: 0, slow: 0, worst: Duration::ZERO, busy: Duration::ZERO }) };
}

/// 后台线程的解码时间。测量程序是单线程的，要靠它扣掉不属于主线程的部分。
static OFFLOADED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
pub struct Span {
    pub frames: u32,
    pub slow: u32,
    pub worst: Duration,
    pub busy: Duration,
}

/// `moving` 表示画面上有东西一直在动，这时两帧隔得太久就是停顿。
pub fn begin(moving: bool) {
    let now = Instant::now();
    if let Some(last) = MOVING.replace(moving.then_some(now))
        && moving
        && now - last >= STALL
    {
        diag::line(format_args!("画面停顿 {} 毫秒（窗口被完全挡住时也会这样）", (now - last).as_millis()));
    }
    START.set(Some(now));
}

/// 放在最外层的最后一个位置。
pub fn end() -> impl IntoElement {
    canvas(|_, _, _| (), |_, _, _, _| finish()).absolute().size_0()
}

fn finish() {
    let Some(took) = START.take().map(|t| t.elapsed()) else { return };
    DRAWS.with_borrow_mut(|d| {
        if let Some(d) = d {
            d.push(took)
        }
    });
    let mut span = SPAN.get();
    span.frames += 1;
    span.busy += took;
    span.worst = span.worst.max(took);
    if took >= SLOW {
        span.slow += 1;
        // 一段里最多记 20 条，免得慢机器上日志本身变成负担
        if span.slow <= 20 {
            diag::line(format_args!("慢帧 {} 毫秒", took.as_millis()));
        }
    }
    SPAN.set(span);
}

/// 结束一段统计并清零，按阶段写进日志。
pub fn take_span() -> Span {
    SPAN.take()
}

/// 主线程上不属于绘制的一段工作，偏慢时记一行。
pub fn watch<R>(what: &str, work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = work();
    let took = start.elapsed();
    if took >= SLOW {
        diag::line(format_args!("{what}占用主线程 {} 毫秒", took.as_millis()));
    }
    result
}

pub fn offload<R>(work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = work();
    OFFLOADED.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    result
}

pub fn collect() {
    DRAWS.set(Some(Vec::new()));
}

/// 取走到目前为止的每帧耗时，以及后台解码用掉的时间。
pub fn drain() -> (Vec<Duration>, Duration) {
    let draws = DRAWS.with_borrow_mut(|d| d.as_mut().map(std::mem::take).unwrap_or_default());
    (draws, Duration::from_nanos(OFFLOADED.swap(0, Ordering::Relaxed)))
}
