//! 公开统计数据：要什么、去哪里取、存在哪里。
//! 键里只有英雄、分路和版本，从类型上就带不出玩家信息。

use std::{collections::HashMap, sync::Arc, time::Duration};

use crate::{
    Fault, Sample,
    disk::{Disk, Place},
    lane::Lane,
    net::{Net, Origin},
    opgg::{self, Build, Matchups, Ranked},
    qq::{self, Augment, AugmentName, KiwiCore, Pick, Tiers},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Web {
    Ranked,
    Aram,
    Counters(i64, Lane),
    Build { champion: i64, lane: Lane, versus: Option<i64> },
    Patches,
    Tiers,
    KiwiHeroes,
    KiwiNames,
    KiwiAugments(i64),
    KiwiCore(i64),
    KiwiItems(i64),
    KiwiSpells(i64),
}

#[derive(Clone, Debug)]
pub(crate) enum WebFact {
    Ranked(Arc<Ranked>),
    /// 大乱斗类的英雄胜率，带版本
    Heroes(Arc<Heroes>),
    Counters(Arc<Matchups>),
    Build(Arc<Build>),
    Patches(Arc<Vec<String>>),
    Tiers(Arc<Tiers>),
    Names(Arc<HashMap<i64, AugmentName>>),
    Augments(Arc<Vec<Augment>>),
    Core(Arc<KiwiCore>),
    Picks(Arc<Vec<Pick>>),
}

#[derive(Debug, Default)]
pub(crate) struct Heroes {
    pub patch: String,
    pub rates: Arc<HashMap<i64, Sample>>,
}

/// 统计口径：翡翠以上。
const TIER: &str = "tier=emerald_plus";
const HOUR: Duration = Duration::from_secs(3600);

impl Web {
    pub fn on_qq(&self) -> bool {
        !matches!(self, Web::Ranked | Web::Aram | Web::Counters(..) | Web::Build { .. })
    }

    /// 要先知道版本才能取的。
    pub fn versioned(&self) -> bool {
        !matches!(self, Web::Ranked | Web::Aram | Web::Patches | Web::KiwiNames)
    }

    pub fn ttl(&self) -> Duration {
        match self {
            Web::Ranked | Web::Aram | Web::Patches | Web::Tiers | Web::KiwiHeroes => 6 * HOUR,
            _ => 12 * HOUR,
        }
    }

    pub fn name(&self) -> String {
        match self {
            Web::Ranked => "opgg-ranked".into(),
            Web::Aram => "opgg-aram".into(),
            Web::Counters(c, lane) => format!("counters-{c}-{}", lane.opgg()),
            Web::Build { champion, lane, versus: None } => format!("build-{champion}-{}", lane.opgg()),
            Web::Build { champion, lane, versus: Some(foe) } => format!("build-{champion}-{}-{foe}", lane.opgg()),
            Web::Patches => "qq-patches".into(),
            Web::Tiers => "tiers".into(),
            Web::KiwiHeroes => "kiwi-heroes".into(),
            Web::KiwiNames => "qq-kiwi-names".into(),
            Web::KiwiAugments(c) => format!("kiwi-augments-{c}"),
            Web::KiwiCore(c) => format!("kiwi-core-{c}"),
            Web::KiwiItems(c) => format!("kiwi-items-{c}"),
            Web::KiwiSpells(c) => format!("kiwi-spells-{c}"),
        }
    }

    fn place(&self, patch: &str) -> Place {
        let source = if self.on_qq() { "qq" } else { "opgg" };
        let folder = if self.versioned() { format!("{source}-{patch}") } else { "latest".into() };
        Place { folder, name: self.name() }
    }

    pub fn path(&self, patch: &str) -> String {
        const RANKED: &str = "/api/global/champions/ranked";
        const QQ: &str = "/go/battle_info/odp_proxy";
        match self {
            Web::Ranked => format!("{RANKED}?{TIER}"),
            Web::Aram => "/api/global/champions/aram?tier=all".into(),
            Web::Counters(c, lane) => format!("{RANKED}/{c}/{}/counters?{TIER}", lane.opgg()),
            Web::Build { champion, lane, versus: None } => format!("{RANKED}/{champion}/{}?{TIER}", lane.opgg()),
            Web::Build { champion, lane, versus: Some(foe) } => {
                format!("{RANKED}/{champion}/{}?target_champion={foe}&{TIER}", lane.opgg())
            }
            Web::Patches => "/go/database/versionlist?zone=lol&from=h5".into(),
            Web::Tiers => format!("{QQ}/lol_101strategy?itier=255&version_id={patch}&lane=ALL&sort_metric=1&sort_order=2"),
            Web::KiwiHeroes => format!("{QQ}/hex_station_hero_rank?version_id={patch}&sort_metric=1&sort_order=2"),
            Web::KiwiNames => "/images/lol/act/img/js/kiwi/kiwi_augments.json".into(),
            Web::KiwiAugments(c) => format!(
                "{QQ}/hex_hero_augment_performance?version_id={patch}&championid={c}&city_id=255&stage=255&rarity=255&gain_filter=255&sort_metric=1&sort_order=2"
            ),
            Web::KiwiCore(c) => format!("{QQ}/hex_station_hero_shoes_core?version_id={patch}&championid={c}"),
            Web::KiwiItems(c) => format!(
                "{QQ}/hex_station_hero_equip_perf?version_id={patch}&championid={c}&augmentid=255&sort_metric=1&sort_order=2&item_type=0&hide_low_sample=1"
            ),
            Web::KiwiSpells(c) => format!("{QQ}/hex_station_hero_summoner_skill?version_id={patch}&championid={c}"),
        }
    }

    /// `Ok(None)` 表示这个版本还没有数据。
    fn read(&self, body: &[u8], patch: &str) -> Result<Option<WebFact>, Fault> {
        Ok(Some(match self {
            Web::Ranked => WebFact::Ranked(opgg::ranked(body)?.into()),
            Web::Aram => {
                let (patch, rates) = opgg::aram(body)?;
                WebFact::Heroes(Heroes { patch, rates: rates.into() }.into())
            }
            Web::Counters(..) => WebFact::Counters(opgg::counters(body)?.into()),
            Web::Build { .. } => WebFact::Build(opgg::build(body)?.into()),
            Web::Patches => WebFact::Patches(qq::patches(body)?.into()),
            Web::KiwiNames => WebFact::Names(qq::kiwi_names(body)?.into()),
            Web::Tiers => return Ok(qq::tiers(body)?.map(|t| WebFact::Tiers(t.into()))),
            Web::KiwiHeroes => {
                let heroes = |rates: HashMap<_, _>| Heroes { patch: patch.into(), rates: rates.into() };
                return Ok(qq::kiwi_heroes(body)?.map(|r| WebFact::Heroes(heroes(r).into())));
            }
            Web::KiwiAugments(_) => return Ok(qq::kiwi_augments(body)?.map(|a| WebFact::Augments(a.into()))),
            Web::KiwiCore(_) => return Ok(qq::kiwi_core(body)?.map(|c| WebFact::Core(c.into()))),
            Web::KiwiItems(_) => return Ok(qq::kiwi_items(body)?.map(|p| WebFact::Picks(p.into()))),
            Web::KiwiSpells(_) => return Ok(qq::kiwi_spells(body)?.map(|p| WebFact::Picks(p.into()))),
        }))
    }
}

/// 拿到的数据；附带的原因表示“旧的，没能更新”。
pub(crate) type Got<T> = Result<(T, Option<Fault>), Fault>;

/// 先看本地，过期的先交出去再更新；连不上就继续用旧的。
/// `patches` 从新到旧，新版本刚上线还没有统计时退回上一版。
pub(crate) async fn fetch(
    net: &Net,
    disk: &Disk,
    origin: Option<&Origin>,
    key: &Web,
    patches: &[String],
    early: impl Fn(WebFact),
) -> Got<WebFact> {
    let none = [String::new()];
    let patches = if key.versioned() { patches } else { &none };
    let mut failed = None;
    for patch in patches {
        let place = key.place(patch);
        let saved = disk.read(&place).and_then(|(body, age)| match key.read(&body, patch) {
            Ok(Some(fact)) => Some((fact, age)),
            _ => {
                disk.forget(&place);
                None
            }
        });
        if let Some((fact, age)) = &saved {
            if *age < key.ttl() {
                return Ok((fact.clone(), failed));
            }
            early(fact.clone());
        }
        if failed.is_none() {
            let answer = match origin {
                Some(origin) => net.get(origin, &key.path(patch), None).await,
                None => Err(Fault::Offline),
            };
            match answer.and_then(|body| Ok((key.read(&body, patch)?, body))) {
                Ok((Some(fact), body)) => {
                    disk.write(&place, &body);
                    return Ok((fact, None));
                }
                Ok((None, _)) => {}
                Err(fault) => failed = Some(fault),
            }
        }
        if let Some((fact, _)) = saved {
            return Ok((fact, failed));
        }
    }
    Err(failed.unwrap_or(Fault::NotFound))
}
