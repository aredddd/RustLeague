//! 大乱斗与海克斯大乱斗：英雄胜率、出装、强化。两种模式的数据绝不混用。

use std::{collections::HashMap, sync::Arc};

use crate::{
    Sample, Status,
    qq::{Augment, AugmentName, KiwiCore, Pick},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HallMode {
    /// 普通大乱斗，数据来自 OP.GG 国际服
    Aram,
    /// 海克斯大乱斗，数据来自掌盟国服
    Kiwi,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HallView {
    pub status: Status,
    /// 不是大乱斗类模式时为空
    pub mode: Option<HallMode>,
    pub patch: String,
    /// 全部英雄的胜率，备战席、卡片和队友头像都从这里查
    pub rates: Arc<HashMap<i64, Sample>>,
    /// 只有海斗有
    pub build: Option<HallBuild>,
}

impl HallView {
    pub fn rate(&self, champion: i64) -> Option<Sample> {
        self.rates.get(&champion).copied()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HallBuild {
    pub champion: i64,
    pub status: Status,
    /// 胜率高的在前，冷门的已经去掉
    pub boots: Vec<Pick>,
    /// 三件套
    pub core: Vec<Pick>,
    /// 单件，包括鞋子和散件
    pub items: Vec<Pick>,
    pub spells: Vec<Pick>,
    /// 推荐的在前。选强化时按编号从这里查
    pub augments: Vec<Augment>,
}

impl HallBuild {
    pub(crate) fn new(
        champion: i64,
        core: Option<&KiwiCore>,
        items: Option<&[Pick]>,
        spells: Option<&[Pick]>,
        augments: Option<&[Augment]>,
        names: Option<&HashMap<i64, AugmentName>>,
    ) -> Self {
        let mut augments = augments.unwrap_or_default().to_vec();
        for augment in &mut augments {
            if let Some(known) = names.and_then(|n| n.get(&augment.id)) {
                augment.name = known.name.clone();
                augment.rarity = augment.rarity.or(known.rarity);
            }
        }
        let core = core.cloned().unwrap_or_default();
        Self {
            champion,
            status: Status::Ready,
            boots: core.boots,
            core: core.core,
            items: items.unwrap_or_default().to_vec(),
            spells: spells.unwrap_or_default().to_vec(),
            augments,
        }
    }

    pub fn augment(&self, id: i64) -> Option<&Augment> {
        self.augments.iter().find(|a| a.id == id)
    }
}
