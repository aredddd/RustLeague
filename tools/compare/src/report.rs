//! 汇总成网页和表格。只有进程类别和数字，没有名字、账号、命令行。

use std::fmt::Write;

use crate::{
    frames::{Sample, Source, Stats, quantile, stats},
    plan::{Action, Side},
};

/// 一组进程在一段时间里的平均占用。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub count: f64,
    pub memory_mb: f64,
    /// 占整机处理器的百分比，和任务管理器口径一致
    pub cpu: f64,
    /// 最忙的那种引擎的占用
    pub gpu: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub round: usize,
    pub side: Side,
    pub action: Action,
    pub ui: Option<Load>,
    pub backend: Option<Load>,
    /// 采不到帧时为空
    pub frames: Option<(Source, String, Sample)>,
}

#[derive(Clone, Debug, Default)]
pub struct About {
    pub when: String,
    pub screen: String,
    pub cores: usize,
    pub battery: bool,
    pub tool: String,
    /// 过程中出过的问题，一句一条
    pub notes: Vec<String>,
    /// 不是真测出来的
    pub demo: bool,
}

/// 某一边某个动作几轮合起来的帧数据。只要有一轮是窗口自己的，就只用窗口的那几轮。
fn merged(all: &[Segment], side: Side, action: Action) -> Option<(Source, Sample, Vec<f64>)> {
    let mine = || all.iter().filter(move |s| s.side == side && s.action == action).filter_map(|s| s.frames.as_ref());
    let source = if mine().any(|f| f.0 == Source::Window) { Source::Window } else { Source::Desktop };
    let mut sum = Sample::default();
    let mut rounds = vec![];
    for (_, _, sample) in mine().filter(|f| f.0 == source) {
        sum.add(sample);
        rounds.extend(stats(&sample.intervals).map(|s| s.fps));
    }
    (sum.seconds > 0.).then_some((source, sum, rounds))
}

fn mean(list: impl Iterator<Item = f64>) -> Option<f64> {
    let list: Vec<f64> = list.collect();
    (!list.is_empty()).then(|| list.iter().sum::<f64>() / list.len() as f64)
}

fn load(all: &[Segment], side: Side, action: Action, of: impl Fn(&Segment) -> Option<Load>) -> Option<Load> {
    let list: Vec<Load> = all.iter().filter(|s| s.side == side && s.action == action).filter_map(of).collect();
    Some(Load {
        count: mean(list.iter().map(|l| l.count))?,
        memory_mb: mean(list.iter().map(|l| l.memory_mb))?,
        cpu: mean(list.iter().map(|l| l.cpu))?,
        gpu: mean(list.iter().filter_map(|l| l.gpu)),
    })
}

fn num(value: Option<f64>, digits: usize, unit: &str) -> String {
    value.map_or("—".into(), |v| format!("{v:.digits$}{unit}"))
}

fn waits(sample: &Sample, q: f64) -> Option<f64> {
    let mut list = sample.waits.clone();
    list.sort_by(f64::total_cmp);
    (list.len() >= 3).then(|| quantile(&list, q))
}

pub fn csv(all: &[Segment]) -> String {
    // 开头的标记让 Excel 认出中文
    let mut out = String::from(
        "\u{feff}轮次,哪边,动作,界面进程数,界面内存MB,界面CPU%,界面GPU%,后台内存MB,后台CPU%,帧来源,显示方式,统计帧数,平均帧率,1%低,P99毫秒,最长一帧毫秒,超过16.7毫秒,超过250毫秒的空档,操作到画面中位毫秒,每秒上屏次数\n",
    );
    for s in all {
        let (ui, back) = (s.ui, s.backend);
        let sample = s.frames.as_ref().map(|f| &f.2);
        let st = sample.and_then(|s| stats(&s.intervals));
        let cell = |v: Option<f64>, d: usize| v.map_or(String::new(), |v| format!("{v:.d$}"));
        let of = |f: fn(&Stats) -> f64, d| cell(st.as_ref().map(f), d);
        let cells = [
            s.round.to_string(),
            s.side.label().into(),
            s.action.label().into(),
            cell(ui.map(|l| l.count), 1),
            cell(ui.map(|l| l.memory_mb), 0),
            cell(ui.map(|l| l.cpu), 2),
            cell(ui.and_then(|l| l.gpu), 1),
            cell(back.map(|l| l.memory_mb), 0),
            cell(back.map(|l| l.cpu), 2),
            s.frames.as_ref().map_or("没采到", |f| f.0.label()).into(),
            s.frames.as_ref().map_or(String::new(), |f| f.1.clone()),
            of(|s| s.count as f64, 0),
            of(|s| s.fps, 1),
            of(|s| s.low, 1),
            of(|s| s.p99, 2),
            of(|s| s.longest, 2),
            of(|s| s.late as f64, 0),
            sample.filter(|_| !s.action.clicks()).map_or(String::new(), |s| s.gaps.to_string()),
            cell(sample.and_then(|s| waits(s, 0.5)), 1),
            cell(sample.filter(|s| s.seconds > 0.).map(|s| s.shown as f64 / s.seconds), 1),
        ];
        let _ = writeln!(out, "{}", cells.join(","));
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 一行两根条，长度按两边较大的那个算。
fn bars(name: &str, values: [Option<f64>; 2], digits: usize, unit: &str) -> String {
    let most = values.iter().flatten().copied().fold(0., f64::max).max(f64::MIN_POSITIVE);
    let mut out = format!("<div class=item><h3>{name}</h3>");
    for (side, value) in [Side::Official, Side::Ours].into_iter().zip(values) {
        let _ = write!(
            out,
            "<div class=bar><span>{}</span><i class={} style=\"width:{:.1}%\"></i><b>{}</b></div>",
            side.label(),
            if side == Side::Ours { "ours" } else { "theirs" },
            value.unwrap_or(0.) / most * 52.,
            num(value, digits, unit),
        );
    }
    out + "</div>"
}

const STYLE: &str = "body{font:16px/1.6 'Microsoft YaHei UI','PingFang SC',sans-serif;background:#0f151c;color:#e9eef1;max-width:1080px;margin:0 auto;padding:32px 24px}
h1{font-size:26px;margin:0}h2{font-size:19px;margin:36px 0 12px}h3{font-size:15px;font-weight:600;margin:0 0 6px}
.dim{color:#a9b6c1}.warn{color:#f59a52}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(400px,1fr));gap:22px 36px}
.bar{display:flex;align-items:center;gap:10px;height:28px}.bar span{flex:0 0 92px;color:#a9b6c1;font-size:14px}.bar i{flex-shrink:0;height:14px;border-radius:3px;min-width:2px}
.ours{background:#f0c665}.theirs{background:#7f8fa0}.bar b{white-space:nowrap;font-variant-numeric:tabular-nums}
.wide{overflow-x:auto}table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}th,td{padding:7px 10px;text-align:right;border-bottom:1px solid #26323e;white-space:nowrap}
th{color:#a9b6c1;font-weight:400;font-size:14px}th:first-child,td:first-child,th:nth-child(2),td:nth-child(2){text-align:left}ul{padding-left:20px;margin:0}";

pub fn html(about: &About, all: &[Segment]) -> String {
    let both = |f: &dyn Fn(Side) -> Option<f64>| [f(Side::Official), f(Side::Ours)];
    let ui = |side, action| load(all, side, action, |s| s.ui);
    let mut out = format!(
        "<!doctype html><html lang=zh-CN><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>对比结果</title><style>{STYLE}</style><h1>官方和 RustLeague</h1><p class=dim>{}</p>",
        escape(&[about.when.as_str(), &about.screen, &format!("{} 线程", about.cores)].join("，"))
    );
    if about.demo {
        out += "<p class=warn>演示数据，不是实测。</p>";
    }
    if about.battery {
        out += "<p class=warn>测的时候没插电源，两边都会偏慢。</p>";
    }
    for note in &about.notes {
        let _ = write!(out, "<p class=warn>{}</p>", escape(note));
    }

    out += "<h2>大厅静止时的占用</h2><div class=grid>";
    out += &bars("内存", both(&|s| ui(s, Action::Idle).map(|l| l.memory_mb)), 0, " MB");
    out += &bars("CPU", both(&|s| ui(s, Action::Idle).map(|l| l.cpu)), 2, "%");
    out += &bars("GPU", both(&|s| ui(s, Action::Idle).and_then(|l| l.gpu)), 1, "%");
    out += &bars("进程数", both(&|s| ui(s, Action::Idle).map(|l| l.count)), 0, " 个");
    out += "</div>";
    let back = |s| load(all, s, Action::Idle, |x| x.backend).map(|l| l.memory_mb);
    let _ = write!(
        out,
        "<p class=dim>两边都要开着的 LeagueClient 后台没算在内：官方时 {}，RustLeague 时 {}。</p>",
        num(back(Side::Official), 0, " MB"),
        num(back(Side::Ours), 0, " MB")
    );

    out += "<h2>操作时的流畅度</h2><div class=wide><table><tr><th>动作<th>哪边<th>平均帧率<th>1% 低<th>P99<th>最长一帧<th>超过 16.7 毫秒<th>操作到画面<th>CPU<th>GPU<th>帧数<th>来源</tr>";
    let mut mixed = false;
    for action in Action::ALL.into_iter().filter(|a| *a != Action::Idle) {
        let sources = [Side::Official, Side::Ours].map(|s| merged(all, s, action).map(|m| m.0));
        mixed |= matches!(sources, [Some(a), Some(b)] if a != b);
        for side in [Side::Official, Side::Ours] {
            let m = merged(all, side, action);
            let st = m.as_ref().and_then(|m| stats(&m.1.intervals));
            let of = |f: fn(&Stats) -> f64, d, unit| num(st.as_ref().map(f), d, unit);
            let load = ui(side, action);
            let late = st.map_or("—".into(), |s| format!("{} 次（{:.1}%）", s.late, s.late as f64 * 100. / s.count as f64));
            let _ = write!(
                out,
                "<tr><td>{}<td>{}<td>{}<td>{}<td>{}<td>{}<td>{late}<td>{}<td>{}<td>{}<td>{}<td>{}</tr>",
                if side == Side::Official { action.label() } else { "" },
                side.label(),
                of(|s| s.fps, 0, ""),
                of(|s| s.low, 0, ""),
                of(|s| s.p99, 1, " 毫秒"),
                of(|s| s.longest, 1, " 毫秒"),
                num(m.as_ref().and_then(|m| waits(&m.1, 0.5)), 0, " 毫秒"),
                num(load.map(|l| l.cpu), 1, "%"),
                num(load.and_then(|l| l.gpu), 1, "%"),
                st.map_or("—".into(), |s| s.count.to_string()),
                m.as_ref().map_or("没采到", |m| m.0.label()),
            );
        }
    }
    out += "</table></div>";
    if mixed {
        out += "<p class=warn>有的动作两边来源不同，一边是窗口，一边是整屏合成，这几行的帧率不能直接比。</p>";
    }

    out += "<h2>三轮是否一致</h2><div class=wide><table><tr><th>动作<th>哪边<th>每轮平均帧率<th>每轮内存</tr>";
    for action in Action::ALL {
        for side in [Side::Official, Side::Ours] {
            let rounds = merged(all, side, action).map_or(vec![], |m| m.2);
            let memory = all.iter().filter(|s| s.side == side && s.action == action).filter_map(|s| s.ui).map(|l| l.memory_mb);
            let join = |list: Vec<f64>| match list.len() {
                0 => "—".to_string(),
                _ => list.iter().map(|v| format!("{v:.0}")).collect::<Vec<_>>().join(" / "),
            };
            let _ = write!(
                out,
                "<tr><td>{}<td>{}<td>{}<td>{} MB</tr>",
                if side == Side::Official { action.label() } else { "" },
                side.label(),
                if action == Action::Idle { "静止不算".into() } else { join(rounds) },
                join(memory.collect()),
            );
        }
    }
    out += "</table></div>";

    let _ = write!(
        out,
        "<h2>口径</h2><ul class=dim>
<li>界面静止时不出帧，这不是卡顿。滚动只统计手在动的时候，点击只统计每次点击后 600 毫秒内。
<li>超过 250 毫秒的空档分不清是停手还是卡住，不进帧率。滚动时这样的空档：官方 {} 次，RustLeague {} 次。
<li>鼠标滚轮一格一格滚时，两格之间可能本来就没有新画面，会拉低平均帧率。用触控板滚更准；“操作到画面”不受这个影响。
<li>来源是“整屏合成”时，说明窗口自己的画面采不到，用的是整个桌面的刷新，别的窗口在动也会算进去。
<li>1% 低是最慢的 1% 帧的平均帧率。内存是各进程独占内存之和。CPU 占整机的比例。
<li>动作是手做的，两边不会完全一样。帧数少于 100 的行只能当参考。
<li>{}</ul></html>",
        gaps(all, Side::Official),
        gaps(all, Side::Ours),
        escape(&about.tool),
    );
    out
}

fn gaps(all: &[Segment], side: Side) -> usize {
    [Action::Friends, Action::Grid].iter().filter_map(|a| merged(all, side, *a)).map(|m| m.1.gaps).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(round: usize, side: Side, action: Action, step: f64) -> Segment {
        let ours = side == Side::Ours;
        let load = |mb| Load { count: if ours { 2. } else { 7. }, memory_mb: mb, cpu: 0.5, gpu: Some(1.) };
        let sample = Sample { intervals: vec![step; 300], waits: vec![step; 20], gaps: 1, shown: 300, seconds: 6. };
        Segment {
            round,
            side,
            action,
            ui: Some(load(if ours { 100. } else { 900. })),
            backend: Some(load(400.)),
            frames: Some((Source::Window, "Composed: Flip".into(), sample)),
        }
    }

    fn whole() -> Vec<Segment> {
        let mut all = vec![];
        for round in 1..=3 {
            for action in Action::ALL {
                all.push(segment(round, Side::Official, action, 8.));
                all.push(segment(round, Side::Ours, action, 5.));
            }
        }
        all
    }

    #[test]
    fn rounds_are_joined_per_side() {
        let page = html(&About::default(), &whole());
        assert!(page.contains("<td>125<td>125<td>8.0 毫秒") && page.contains("<td>200<td>200<td>5.0 毫秒"));
        assert!(page.contains("900 MB") && page.contains("100 MB") && page.contains("200 / 200 / 200"));
        assert!(!page.contains("不能直接比") && !page.contains("http"));
        if let Some(out) = std::env::var_os("COMPARE_DEMO") {
            let about = About {
                when: "2026-12-23 12:00".into(),
                screen: "2560x1600 240Hz".into(),
                cores: 24,
                demo: true,
                ..About::default()
            };
            std::fs::write(out, html(&about, &whole())).unwrap();
        }
    }

    #[test]
    fn missing_and_mixed_sources_are_said_plainly() {
        let mut all = whole();
        for s in all.iter_mut().filter(|s| s.side == Side::Official) {
            match s.action {
                Action::Grid => s.frames = None,
                _ => s.frames.as_mut().unwrap().0 = Source::Desktop,
            }
        }
        let page = html(&About::default(), &all);
        assert!(page.contains("没采到") && page.contains("整屏合成") && page.contains("不能直接比"));
        assert!(html(&About::default(), &[]).contains("—"));
    }

    #[test]
    fn the_table_has_one_full_row_per_segment() {
        let all = whole();
        let text = csv(&all);
        assert!(text.starts_with('\u{feff}'));
        let widths: Vec<usize> = text.lines().map(|l| l.split(',').count()).collect();
        assert_eq!(widths.len(), all.len() + 1);
        assert!(widths.iter().all(|w| *w == widths[0]));
    }
}
