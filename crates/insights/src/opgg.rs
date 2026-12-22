//! OP.GG 的英雄数据（国际服）。字段以 2026-12-23 的真实响应为准。

use std::collections::HashMap;

use serde::Deserialize;

use crate::{Fault, Sample, lane::Lane, lane::LaneRates};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ranked {
    pub patch: String,
    /// 每路每个英雄的胜率与场次
    pub base: [HashMap<i64, Sample>; 5],
    pub rates: LaneRates,
}

/// 某英雄在某路被别人对上时，**对方**的胜率。
pub(crate) type Matchups = HashMap<i64, Sample>;

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
    #[serde(default)]
    meta: Meta,
}

#[derive(Default, Deserialize)]
struct Meta {
    #[serde(default)]
    version: String,
}

fn open<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Result<Envelope<T>, Fault> {
    serde_json::from_slice(body).map_err(|_| Fault::BadData)
}

/// 版本号会用来拼路径和目录名，必须只有数字和点。
pub(crate) fn valid_patch(patch: &str) -> bool {
    (1..=12).contains(&patch.len()) && !patch.starts_with('.') && patch.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

pub(crate) fn ranked(body: &[u8]) -> Result<Ranked, Fault> {
    #[derive(Deserialize)]
    struct Champion {
        id: i64,
        positions: Option<Vec<Position>>,
    }
    #[derive(Deserialize)]
    struct Position {
        name: String,
        stats: Stats,
    }
    #[derive(Deserialize)]
    struct Stats {
        play: u64,
        win_rate: f64,
        role_rate: f64,
    }
    let parsed: Envelope<Vec<Champion>> = open(body)?;
    if parsed.data.is_empty() || !valid_patch(&parsed.meta.version) {
        return Err(Fault::BadData);
    }
    let mut out = Ranked { patch: parsed.meta.version, ..Default::default() };
    for champion in parsed.data {
        for position in champion.positions.into_iter().flatten() {
            let Some(lane) = Lane::parse(&position.name) else { continue };
            let Stats { play, win_rate, role_rate } = position.stats;
            out.base[lane as usize].insert(champion.id, Sample { win_rate, games: play });
            out.rates.entry(champion.id).or_default()[lane as usize] = role_rate;
        }
    }
    Ok(out)
}

/// 响应里的胜场是**被查询英雄**的，换成对手视角要取反。2026-12-23 用 266 与 777 互查核对过。
pub(crate) fn counters(body: &[u8]) -> Result<Matchups, Fault> {
    let parsed: Envelope<Vec<Row>> = open(body)?;
    Ok(parsed.data.iter().filter_map(Row::for_opponent).collect())
}

#[derive(Clone, Copy, Deserialize)]
struct Row {
    champion_id: i64,
    play: u64,
    win: u64,
}

impl Row {
    fn for_opponent(&self) -> Option<(i64, Sample)> {
        let lost = self.play.checked_sub(self.win).filter(|_| self.play > 0)?;
        Some((self.champion_id, Sample { win_rate: lost as f64 / self.play as f64, games: self.play }))
    }
}

/// 普通大乱斗每个英雄的胜率。
pub(crate) fn aram(body: &[u8]) -> Result<(String, HashMap<i64, Sample>), Fault> {
    #[derive(Deserialize)]
    struct Champion {
        id: i64,
        average_stats: Option<Stats>,
    }
    #[derive(Deserialize)]
    struct Stats {
        play: u64,
        win_rate: f64,
    }
    let parsed: Envelope<Vec<Champion>> = open(body)?;
    if parsed.data.is_empty() {
        return Err(Fault::BadData);
    }
    let rows = parsed.data.into_iter().filter_map(|c| {
        let stats = c.average_stats?;
        Some((c.id, Sample { win_rate: stats.win_rate, games: stats.play }))
    });
    Ok((parsed.meta.version, rows.collect()))
}

/// 一种选择的原始统计。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tally<T> {
    pub what: T,
    pub sample: Sample,
    pub pick_rate: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Build {
    pub spells: Vec<Tally<Vec<i64>>>,
    pub starter: Vec<Tally<Vec<i64>>>,
    pub boots: Vec<Tally<Vec<i64>>>,
    pub core: Vec<Tally<Vec<i64>>>,
    pub late: Vec<Tally<Vec<i64>>>,
    pub runes: Vec<Tally<RuneSet>>,
    pub skills: Vec<Tally<String>>,
    /// 我方视角的对位战绩
    pub versus: Matchups,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RuneSet {
    pub primary: i64,
    pub sub: i64,
    /// 基石加三行
    pub main: [i64; 4],
    pub second: [i64; 2],
    pub shards: [i64; 3],
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPick {
    ids: Vec<serde_json::Value>,
    play: u64,
    win: u64,
    pick_rate: f64,
    primary_page_id: i64,
    primary_rune_ids: Vec<i64>,
    secondary_page_id: i64,
    secondary_rune_ids: Vec<i64>,
    stat_mod_ids: Vec<i64>,
}

impl RawPick {
    fn row<T>(&self, what: T) -> Option<Tally<T>> {
        let win_rate = self.win as f64 / self.play as f64;
        (self.play > 0).then_some(Tally { what, sample: Sample { win_rate, games: self.play }, pick_rate: self.pick_rate })
    }

    fn numbers(&self) -> Option<Tally<Vec<i64>>> {
        let ids: Vec<i64> = self.ids.iter().filter_map(|v| v.as_i64()).collect();
        self.row(ids).filter(|r| !r.what.is_empty())
    }

    /// 不完整的符文页直接丢掉，绝不补默认值。
    fn runes(&self) -> Option<Tally<RuneSet>> {
        self.row(RuneSet {
            primary: self.primary_page_id,
            sub: self.secondary_page_id,
            main: self.primary_rune_ids[..].try_into().ok()?,
            second: self.secondary_rune_ids[..].try_into().ok()?,
            shards: self.stat_mod_ids[..].try_into().ok()?,
        })
    }

    fn skills(&self) -> Option<Tally<String>> {
        let order: Vec<&str> = self.ids.iter().filter_map(|v| v.as_str()).collect();
        self.row(order.join(" > ")).filter(|r| !r.what.is_empty())
    }
}

pub(crate) fn build(body: &[u8]) -> Result<Build, Fault> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Data {
        summoner_spells: Vec<RawPick>,
        starter_items: Vec<RawPick>,
        boots: Vec<RawPick>,
        core_items: Vec<RawPick>,
        last_items: Vec<RawPick>,
        runes: Vec<RawPick>,
        skill_masteries: Vec<RawPick>,
        counters: Vec<Row>,
    }
    let data = open::<Data>(body)?.data;
    let items = |rows: &[RawPick]| rows.iter().filter_map(RawPick::numbers).collect();
    Ok(Build {
        spells: items(&data.summoner_spells),
        starter: items(&data.starter_items),
        boots: items(&data.boots),
        core: items(&data.core_items),
        late: items(&data.last_items),
        runes: data.runes.iter().filter_map(RawPick::runes).collect(),
        skills: data.skill_masteries.iter().filter_map(RawPick::skills).collect(),
        versus: data
            .counters
            .iter()
            .filter(|r| r.play > 0)
            .map(|r| (r.champion_id, Sample { win_rate: r.win as f64 / r.play as f64, games: r.play }))
            .collect(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    macro_rules! real {
        ($name:literal) => {
            include_bytes!(concat!("../../mock-lcu/data/remote/", $name, ".json"))
        };
    }
    pub(crate) use real;

    #[test]
    fn real_overview_covers_every_lane() {
        let r = ranked(real!("opgg-ranked")).unwrap();
        assert_eq!(r.patch, "16.24");
        assert!(r.base.iter().all(|lane| lane.len() >= 40));
        assert_eq!(r.base[Lane::Top as usize][&86].games, 159_403);
        assert!(r.rates[&86][Lane::Top as usize] > 0.9);
    }

    /// 两边互查同一对局，换算成同一视角后应当一致。
    #[test]
    fn counters_are_flipped_to_the_opponent() {
        let into_266 = counters(real!("opgg-counters-266-top")).unwrap();
        let into_777 = counters(real!("opgg-counters-777-top")).unwrap();
        assert!((into_266[&777].win_rate + into_777[&266].win_rate - 1.0).abs() < 0.005);
        assert!((into_266[&777].win_rate - 1415.0 / 3013.0).abs() < 1e-9);
    }

    #[test]
    fn real_build_has_complete_runes() {
        let b = build(real!("opgg-build-266-top")).unwrap();
        assert_eq!(b.spells[0].what, [4, 14]);
        assert_eq!(b.runes[0].what.main[0], 8010);
        assert_eq!(b.skills[0].what, "Q > E > W");
        assert!(b.versus.len() > 50);
    }

    #[test]
    fn broken_rows_are_dropped_not_padded() {
        let b = build(
            br#"{"data":{"runes":[{"play":9,"win":5,"primary_rune_ids":[1,2],"secondary_rune_ids":[],"stat_mod_ids":[]}],"boots":[{"ids":[1],"play":0,"win":0}]}}"#,
        )
        .unwrap();
        assert!(b.runes.is_empty() && b.boots.is_empty());
        assert_eq!(ranked(b"<html>"), Err(Fault::BadData));
        assert_eq!(ranked(br#"{"data":[]}"#), Err(Fault::BadData));
    }

    #[test]
    fn patch_from_the_network_cannot_become_a_path() {
        assert!(valid_patch("16.24"));
        assert!(!valid_patch("../..") && !valid_patch("") && !valid_patch("16/24"));
    }
}
