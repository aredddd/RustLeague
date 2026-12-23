//! 解析 PresentMon 2.6.1 的 CSV，算帧间隔。
//!
//! 界面静止时不出帧，所以不能把所有间隔都算成卡顿。规则：
//! - 滚动：只看手在动的时候（最近一次输入之后 150 毫秒内）开始的间隔。
//! - 点击：只看每次点击之后 600 毫秒内。
//! - 超过 250 毫秒的空档分不清是停手还是卡住，不进帧率，单独数出来。

use std::collections::BTreeMap;

use anyhow::{Context, bail};

const HAND: f64 = 150.;
const AFTER_CLICK: f64 = 600.;
const GAP: f64 = 250.;
pub const LATE: f64 = 1000. / 60.;

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// 不带 .exe 的进程名
    pub app: String,
    /// 同一个进程可能有几个画面
    pub chain: (u32, String),
    /// 出现在屏幕上的时刻，毫秒，和系统高精度时钟同源
    pub at: f64,
    pub mode: String,
}

/// `frequency` 是系统高精度时钟每秒的刻度数。没有真正上屏的帧不算。
pub fn parse(csv: &str, frequency: f64) -> anyhow::Result<Vec<Frame>> {
    let mut lines = csv.trim_start_matches('\u{feff}').lines();
    let head: Vec<&str> = lines.next().context("PresentMon 没有输出")?.trim_end().split(',').collect();
    let column = |name: &str| head.iter().position(|h| *h == name).with_context(|| format!("PresentMon 输出里没有 {name}"));
    let (app, pid, chain) = (column("Application")?, column("ProcessID")?, column("SwapChainAddress")?);
    let (time, until, mode) = (column("TimeInQPC")?, column("MsUntilDisplayed")?, column("PresentMode")?);
    if frequency <= 0. {
        bail!("系统时钟频率不对");
    }
    let mut out = vec![];
    for line in lines {
        let cells: Vec<&str> = line.trim_end().split(',').collect();
        // 最后一行可能只写了一半
        if cells.len() != head.len() {
            continue;
        }
        let (Ok(pid), Ok(time), Ok(until)) = (cells[pid].parse(), cells[time].parse::<f64>(), cells[until].parse::<f64>()) else {
            continue;
        };
        let name = cells[app];
        out.push(Frame {
            app: name.strip_suffix(".exe").unwrap_or(name).into(),
            chain: (pid, cells[chain].into()),
            at: time / frequency * 1000. + until,
            mode: cells[mode].into(),
        });
    }
    Ok(out)
}

/// 这一段的帧从哪来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 窗口自己提交的画面
    Window,
    /// 窗口自己的采不到，退回整个桌面合成的画面
    Desktop,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Window => "窗口",
            Source::Desktop => "整屏合成",
        }
    }
}

/// 取时段内出帧最多的那个画面，返回排好序的上屏时刻和显示方式。
pub fn pick(frames: &[Frame], span: (f64, f64), owns: impl Fn(&str) -> bool) -> Option<(Vec<f64>, String)> {
    let mut chains: BTreeMap<&(u32, String), Vec<&Frame>> = BTreeMap::new();
    for f in frames.iter().filter(|f| f.at >= span.0 && f.at <= span.1 && owns(&f.app)) {
        chains.entry(&f.chain).or_default().push(f);
    }
    let best = chains.into_values().max_by_key(|c| c.len())?;
    let mut modes: BTreeMap<&str, usize> = BTreeMap::new();
    best.iter().for_each(|f| *modes.entry(&f.mode).or_default() += 1);
    let mode = modes.into_iter().max_by_key(|m| m.1).map_or(String::new(), |m| m.0.into());
    let mut at: Vec<f64> = best.iter().map(|f| f.at).collect();
    at.sort_by(f64::total_cmp);
    // 同一次刷新里提交的几帧，眼睛只看得到一次
    at.dedup_by(|b, a| *b - *a < 0.2);
    Some((at, mode))
}

/// 一段里取出来的样本。几轮的可以接在一起再算。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub intervals: Vec<f64>,
    /// 操作之后多久看到第一次画面变化
    pub waits: Vec<f64>,
    /// 太长、分不清是停手还是卡住的空档
    pub gaps: usize,
    /// 时段里一共上屏多少次
    pub shown: usize,
    pub seconds: f64,
}

impl Sample {
    pub fn add(&mut self, other: &Sample) {
        self.intervals.extend(&other.intervals);
        self.waits.extend(&other.waits);
        self.gaps += other.gaps;
        self.shown += other.shown;
        self.seconds += other.seconds;
    }
}

/// `inputs` 是操作发生的时刻：滚动时是每次鼠标输入，点击时是每次按下。
pub fn sample(at: &[f64], inputs: &[f64], span: (f64, f64), clicks: bool) -> Sample {
    let mut out = Sample { shown: at.len(), seconds: (span.1 - span.0) / 1000., ..Default::default() };
    let reach = if clicks { AFTER_CLICK } else { HAND };
    // 每一帧开始时，手是不是在动
    let live = |t: f64| {
        let last = inputs.partition_point(|&i| i <= t);
        last > 0 && t - inputs[last - 1] <= reach
    };
    for pair in at.windows(2) {
        let long = pair[1] - pair[0];
        match () {
            _ if !live(pair[0]) => {}
            _ if long > GAP => out.gaps += 1,
            _ => out.intervals.push(long),
        }
    }
    for &input in inputs {
        let next = at.partition_point(|&t| t <= input);
        if let Some(wait) = at.get(next).map(|t| t - input).filter(|w| *w <= GAP) {
            out.waits.push(wait);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub fps: f64,
    /// 最慢的百分之一帧的平均帧率
    pub low: f64,
    pub p99: f64,
    pub longest: f64,
    pub late: usize,
    pub count: usize,
}

/// 样本太少时不出数。
pub fn stats(intervals: &[f64]) -> Option<Stats> {
    if intervals.len() < 10 {
        return None;
    }
    let mut sorted = intervals.to_vec();
    sorted.sort_by(f64::total_cmp);
    let count = sorted.len();
    let slowest = &sorted[count - count.div_ceil(100)..];
    Some(Stats {
        fps: 1000. * count as f64 / sorted.iter().sum::<f64>(),
        low: 1000. * slowest.len() as f64 / slowest.iter().sum::<f64>(),
        p99: quantile(&sorted, 0.99),
        longest: sorted[count - 1],
        // 60 赫兹下正好一帧的间隔会有一点抖动，不算迟到
        late: sorted.iter().filter(|&&i| i > LATE + 0.05).count(),
        count,
    })
}

/// 已经排好序的一列里，第 `q` 分位（取最近的一个样本）。
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.clamp(1, sorted.len().max(1)) - 1).copied().unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 列名和数值格式取自 PresentMon v2.6.1 仓库的 Tests/Gold/test_case_0.csv
    const HEAD: &str = "\u{feff}Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,FrameType,TimeInQPC,MsBetweenSimulationStart,MsBetweenPresents,MsBetweenDisplayChange,MsInPresentAPI,MsRenderPresentLatency,MsUntilDisplayed,MsPCLatency,CPUStartQPC,MsBetweenAppStart,MsCPUBusy,MsCPUWait,MsGPULatency,MsGPUTime,MsGPUBusy,MsGPUWait,MsVideoBusy,MsAnimationError,AnimationTime,MsFlipDelay,MsAllInputToPhotonLatency,MsClickToPhotonLatency,MsInstrumentedLatency";

    fn row(app: &str, pid: u32, chain: &str, qpc: u64, until: &str) -> String {
        format!(
            "{app},{pid},{chain},DXGI,1,0,0,Composed: Flip,Application,{qpc},NA,16.4,16.6,0.08,0.06,{until},NA,2076511276,16.3,16.3,0.08,0.8,15.5,1.0,14.4,0.0000,NA,332.7,NA,NA,NA,NA"
        )
    }

    #[test]
    fn reads_the_real_header_and_skips_undisplayed_and_broken_rows() {
        let csv = [
            HEAD.into(),
            row("LeagueClientUxRender.exe", 7, "0x1", 10_000_000, "5.5"),
            row("LeagueClientUxRender.exe", 7, "0x1", 10_100_000, "NA"),
            "LeagueClientUxRender.exe,7,0x".into(),
        ]
        .join("\r\n");
        let frames = parse(&csv, 10_000_000.).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(
            (frames[0].app.as_str(), frames[0].at, frames[0].mode.as_str()),
            ("LeagueClientUxRender", 1005.5, "Composed: Flip")
        );
    }

    #[test]
    fn a_different_header_is_an_error_not_a_guess() {
        assert!(parse("Application,ProcessID\nx.exe,1", 1e7).is_err());
        assert!(parse("", 1e7).is_err());
    }

    #[test]
    fn takes_the_busiest_picture_of_the_right_process() {
        let frame = |app: &str, chain: &str, at: f64| Frame { app: app.into(), chain: (1, chain.into()), at, mode: "x".into() };
        let mut all: Vec<Frame> = (0..20).map(|i| frame("a", "main", i as f64 * 10.)).collect();
        all.extend((0..3).map(|i| frame("a", "small", i as f64)));
        all.extend((0..90).map(|i| frame("other", "main", i as f64)));
        assert_eq!(pick(&all, (0., 100.), |n| n == "a").unwrap().0.len(), 11);
        assert!(pick(&all, (0., 100.), |n| n == "none").is_none());
    }

    #[test]
    fn standing_still_is_not_a_stutter() {
        // 滚半秒，停两秒，再滚半秒
        let burst = |from: f64| (0..50).map(move |i| from + i as f64 * 10.);
        let at: Vec<f64> = burst(0.).chain(burst(2500.)).collect();
        let s = sample(&at, &at, (0., 3000.), false);
        assert_eq!((s.intervals.len(), s.gaps), (98, 1));
        assert_eq!(stats(&s.intervals).unwrap().late, 0);
        // 没有操作，一个间隔都不统计
        assert!(sample(&at, &[], (0., 3000.), false).intervals.is_empty());
    }

    #[test]
    fn a_stutter_while_scrolling_is_counted() {
        let mut at: Vec<f64> = (0..100).map(|i| i as f64 * 5.).collect();
        at.iter_mut().skip(50).for_each(|t| *t += 80.);
        let inputs: Vec<f64> = (0..60).map(|i| i as f64 * 10.).collect();
        let s = stats(&sample(&at, &inputs, (0., 600.), false).intervals).unwrap();
        assert_eq!((s.late, s.longest), (1, 85.));
    }

    #[test]
    fn clicks_only_look_at_the_moment_after() {
        // 点一下，20 毫秒后开始动 200 毫秒，之后不出帧，直到两秒后鼠标划过别处
        let at: Vec<f64> = (0..21).map(|i| 1020. + i as f64 * 10.).chain([3000., 3100.]).collect();
        let s = sample(&at, &[1000.], (0., 4000.), true);
        assert_eq!((s.intervals.len(), s.gaps, s.waits.as_slice()), (20, 1, [20.].as_slice()));
    }

    #[test]
    fn numbers_match_a_hand_calculation() {
        let mut list = vec![10.; 198];
        list.extend([20., 40.]);
        let s = stats(&list).unwrap();
        assert!((s.fps - 1000. * 200. / 2040.).abs() < 1e-9);
        assert!((s.low - 1000. / 30.).abs() < 1e-9);
        assert_eq!((s.p99, s.longest, s.late, s.count), (10., 40., 2, 200));
        assert_eq!(stats(&[10.; 9]), None);
        assert_eq!(stats(&[1000. / 60.; 100]).unwrap().late, 0);
    }
}
