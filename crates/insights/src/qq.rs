//! 腾讯掌盟的公开统计（国服）：峡谷英雄榜与海克斯大乱斗。
//! 接口与分隔格式的解读改写自 LeagueAkari（MIT，见 THIRD_PARTY_NOTICES.md），
//! 2026-12-23 用 16.24 的真实响应核对过。不需要登录，也不带任何玩家信息。

use std::collections::HashMap;

use serde::Deserialize;

use crate::{Fault, Sample, lane::Lane, opgg::valid_patch};

/// 国服峡谷某英雄某路的数据。来源不给场次。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CnRate {
    pub win_rate: f64,
    pub pick_rate: f64,
    /// 0 最强
    pub tier: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rarity {
    Silver,
    Gold,
    Prismatic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Augment {
    pub id: i64,
    /// 名录里没有时为空，界面用占位
    pub name: String,
    pub rarity: Option<Rarity>,
    pub sample: Sample,
    /// 比这个英雄的平均胜率高多少
    pub lift: f64,
    /// 来源给的评级，S 最好
    pub grade: String,
}

/// 海斗里一种出装或技能组合。
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub ids: Vec<i64>,
    pub sample: Sample,
    pub pick_rate: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AugmentName {
    pub name: String,
    pub rarity: Option<Rarity>,
}

/// 外壳里再套一层 JSON 文本。空文本是“这个版本还没有数据”，与格式错误分开。
fn payload<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Result<Option<T>, Fault> {
    #[derive(Deserialize)]
    struct Shell {
        code: i64,
        data: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        #[serde(default)]
        result: String,
    }
    let shell: Shell = serde_json::from_slice(body).map_err(|_| Fault::BadData)?;
    if shell.code != 0 {
        return Err(Fault::BadData);
    }
    if shell.data.result.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&shell.data.result).map(Some).map_err(|_| Fault::BadData)
}

fn rows(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.split('#').filter(|r| !r.is_empty() && *r != "-1").map(|r| r.split('_').collect())
}

/// 百分数文本转成 0 到 1。
fn percent(row: &[&str], at: usize) -> Option<f64> {
    row.get(at)?.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v / 100.0)
}

fn whole<T: std::str::FromStr>(row: &[&str], at: usize) -> Option<T> {
    row.get(at)?.parse().ok()
}

/// 有内容却一行都读不懂，说明格式变了，不能当成“没有数据”。
fn parsed<T, C: FromIterator<T>>(text: &str, read: impl Fn(&[&str]) -> Option<T>) -> Result<C, Fault> {
    let total = rows(text).count();
    let good: Vec<T> = rows(text).filter_map(|r| read(&r)).collect();
    if total > 0 && good.is_empty() { Err(Fault::BadData) } else { Ok(good.into_iter().collect()) }
}

#[derive(Deserialize)]
struct List {
    #[serde(alias = "data_details")]
    datadetails: String,
}

/// 版本名，最新的在前。
pub(crate) fn patches(body: &[u8]) -> Result<Vec<String>, Fault> {
    #[derive(Deserialize)]
    struct Shell {
        data: Vec<Patch>,
    }
    #[derive(Deserialize)]
    struct Patch {
        name: String,
    }
    let shell: Shell = serde_json::from_slice(body).map_err(|_| Fault::BadData)?;
    let names: Vec<String> = shell.data.into_iter().map(|p| p.name).filter(|n| valid_patch(n)).take(2).collect();
    if names.is_empty() { Err(Fault::BadData) } else { Ok(names) }
}

pub(crate) type Tiers = HashMap<(i64, Lane), CnRate>;

pub(crate) fn tiers(body: &[u8]) -> Result<Option<Tiers>, Fault> {
    let Some(list) = payload::<List>(body)? else { return Ok(None) };
    parsed(&list.datadetails, |r| {
        let rate =
            CnRate { tier: r.get(2)?.strip_prefix('T')?.parse().ok()?, win_rate: percent(r, 4)?, pick_rate: percent(r, 5)? };
        Some(((whole(r, 1)?, Lane::parse(r.get(3)?)?), rate))
    })
    .map(Some)
}

/// 海斗英雄胜率。来源给的是胜场，场次由胜场除以胜率得出。
pub(crate) fn kiwi_heroes(body: &[u8]) -> Result<Option<HashMap<i64, Sample>>, Fault> {
    let Some(list) = payload::<List>(body)? else { return Ok(None) };
    parsed(&list.datadetails, |r| {
        let (win_rate, wins) = (percent(r, 3)?, whole::<f64>(r, 4)?);
        let games = if win_rate > 0.0 { (wins / win_rate).round() as u64 } else { 0 };
        Some((whole(r, 1)?, Sample { win_rate, games }))
    })
    .map(Some)
}

/// 某英雄的海克斯强化，保留来源的顺序：按胜率下限排，小样本自然靠后。
pub(crate) fn kiwi_augments(body: &[u8]) -> Result<Option<Vec<Augment>>, Fault> {
    let Some(list) = payload::<List>(body)? else { return Ok(None) };
    let all: Vec<Augment> = parsed(&list.datadetails, |r| {
        let rarity = match *r.get(2)? {
            "1" => Some(Rarity::Silver),
            "2" => Some(Rarity::Gold),
            "3" => Some(Rarity::Prismatic),
            _ => None,
        };
        let sample = Sample { win_rate: percent(r, 5)?, games: whole(r, 4)? };
        let grade = r.get(9)?.to_string();
        Some(Augment { id: whole(r, 1)?, name: String::new(), rarity, sample, lift: percent(r, 6)?, grade })
    })?;
    Ok(Some(all.into_iter().filter(|a| a.id > 0).collect()))
}

/// 太冷门的组合胜率没有意义：来源自己的榜首就有只打过 7 局的。
const MIN_GAMES: u64 = 300;
const MIN_PICK: f64 = 0.01;

fn combos(text: &str) -> Result<Vec<Pick>, Fault> {
    let mut list: Vec<Pick> = parsed(text, |r| {
        let ids: Vec<i64> = r.first()?.split(',').filter_map(|v| v.parse().ok()).collect();
        let sample = Sample { win_rate: percent(r, 2)?, games: whole(r, 5)? };
        Some(Pick { ids, sample, pick_rate: percent(r, 4)? })
    })?;
    list.retain(|p| !p.ids.is_empty() && p.sample.games >= MIN_GAMES && p.pick_rate >= MIN_PICK);
    list.sort_by(|a, b| b.sample.win_rate.total_cmp(&a.sample.win_rate));
    Ok(list)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KiwiCore {
    pub boots: Vec<Pick>,
    pub core: Vec<Pick>,
}

pub(crate) fn kiwi_core(body: &[u8]) -> Result<Option<KiwiCore>, Fault> {
    #[derive(Deserialize)]
    struct Raw {
        shoes_details: String,
        triple_details: String,
    }
    let Some(raw) = payload::<Raw>(body)? else { return Ok(None) };
    Ok(Some(KiwiCore { boots: combos(&raw.shoes_details)?, core: combos(&raw.triple_details)? }))
}

pub(crate) fn kiwi_spells(body: &[u8]) -> Result<Option<Vec<Pick>>, Fault> {
    let Some(list) = payload::<List>(body)? else { return Ok(None) };
    combos(&list.datadetails).map(Some)
}

/// 单件装备：编号、胜率、登场率、场次、胜场。适配度一列有时插在中间，所以从后往前数。
pub(crate) fn kiwi_items(body: &[u8]) -> Result<Option<Vec<Pick>>, Fault> {
    let Some(list) = payload::<List>(body)? else { return Ok(None) };
    let mut items: Vec<Pick> = parsed(&list.datadetails, |r| {
        // 末尾可能还有一列中文说明
        let end = r.iter().rposition(|v| v.parse::<f64>().is_ok())? + 1;
        let tail = &r[end.checked_sub(3).filter(|&at| at >= 2)?..end];
        let sample = Sample { win_rate: percent(r, 1)?, games: whole(tail, 1)? };
        Some(Pick { ids: vec![whole(r, 0)?], sample, pick_rate: percent(tail, 0)? })
    })?;
    items.retain(|p| p.sample.games >= MIN_GAMES && p.pick_rate >= MIN_PICK);
    items.sort_by(|a, b| b.sample.win_rate.total_cmp(&a.sample.win_rate));
    Ok(Some(items))
}

pub(crate) fn kiwi_names(body: &[u8]) -> Result<HashMap<i64, AugmentName>, Fault> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "augmentID")]
        id: i64,
        #[serde(default)]
        name_cn: String,
        #[serde(default)]
        level: String,
    }
    let list: Vec<Raw> = serde_json::from_slice(body).map_err(|_| Fault::BadData)?;
    let rarity = |level: &str| match level {
        "kSilver" => Some(Rarity::Silver),
        "kGold" => Some(Rarity::Gold),
        "kPrismatic" => Some(Rarity::Prismatic),
        _ => None,
    };
    Ok(list.into_iter().map(|r| (r.id, AugmentName { rarity: rarity(&r.level), name: r.name_cn })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opgg::tests::real;

    #[test]
    fn real_patches_and_tiers() {
        assert_eq!(patches(real!("qq-patches")).unwrap(), ["16.24", "16.23"]);
        let t = tiers(real!("qq-tiers")).unwrap().unwrap();
        let bard = t[&(63, Lane::Support)];
        assert_eq!((bard.tier, bard.win_rate), (0, 0.5227));
        assert!(t.len() > 200);
    }

    #[test]
    fn real_kiwi_heroes_have_plausible_samples() {
        let h = kiwi_heroes(real!("qq-kiwi-heroes")).unwrap().unwrap();
        assert_eq!(h.len(), 173);
        assert_eq!(h[&157].win_rate, 0.5889);
        assert!((6_700_000..6_900_000).contains(&h[&157].games));
    }

    #[test]
    fn real_kiwi_build() {
        let a = kiwi_augments(real!("qq-kiwi-augments-103")).unwrap().unwrap();
        assert!(a.iter().all(|a| a.id > 0) && a.len() > 100);
        assert_eq!((a[0].id, a[0].rarity, a[0].grade.as_str()), (1388, Some(Rarity::Prismatic), "S"));
        let core = kiwi_core(real!("qq-kiwi-core-103")).unwrap().unwrap();
        assert_eq!(core.core[0].ids, [3089, 3157, 6655], "按胜率排");
        assert!(core.boots.iter().all(|b| b.pick_rate >= MIN_PICK));
        let spells = kiwi_spells(real!("qq-kiwi-spells-103")).unwrap().unwrap();
        assert!(spells.iter().all(|s| s.sample.games >= MIN_GAMES), "只打过 7 局的组合不能排第一");
        let items = kiwi_items(real!("qq-kiwi-items-103")).unwrap().unwrap();
        let first = items.iter().find(|i| i.ids == [3089]).unwrap();
        assert_eq!((first.sample.games, first.pick_rate), (2_465_663, 0.6589));
        assert!(kiwi_names(real!("qq-kiwi-names")).unwrap()[&1001].name.contains("泰坦"));
    }

    #[test]
    fn empty_is_not_an_error_but_garbage_is() {
        assert_eq!(tiers(br#"{"code":0,"data":{"result":""}}"#), Ok(None));
        assert_eq!(tiers(br#"{"code":7,"data":{"result":""}}"#), Err(Fault::BadData));
        assert_eq!(tiers(br#"{"code":0,"data":{"result":"{\"datadetails\":\"a|b#c|d\"}"}}"#), Err(Fault::BadData));
    }
}
