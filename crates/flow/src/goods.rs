//! 战利品、任务与活动、商城的数据：按需读取、缓存、换算成界面能直接用的样子。
//! 花东西的流程在 [`crate::deal`]，这里只读不写。

use std::collections::{HashMap, HashSet};

use lcu::{json::parse_list, slim, types::*};
use serde_json::Value;

use crate::{
    Millis,
    deal::DealKind,
    model::{Effects, Model},
};

pub mod uri {
    pub const LOOT: &str = "/lol-loot/v1/player-loot-map";
    pub const RECIPES: &str = "/lol-loot/v1/recipes/initial-item/";
    pub const MISSIONS: &str = "/lol-missions/v1/missions";
    /// 推送用的地址不带查询串
    pub const GRANTS_PUSH: &str = "/lol-rewards/v1/grants";
    pub const GRANTS: &str = "/lol-rewards/v1/grants?status=PENDING_SELECTION";
    pub const EVENTS: &str = "/lol-event-hub/v1/events";
    pub const CATALOG: &str = lcu::slim::CATALOG;
    pub const WALLET_PUSH: &str = "/lol-inventory/v1/wallet";
    /// 数组参数要写成 JSON 数组（国服实测工具的写法）
    pub const WALLET: &str = "/lol-inventory/v1/wallet?currencyTypes=%5B%22IP%22,%22RP%22%5D";

    pub fn owned(kind: &str) -> String {
        format!("/lol-inventory/v1/inventory?inventoryTypes=%5B%22{kind}%22%5D")
    }
    pub fn purchasable(kind: &str, id: i64) -> String {
        format!("/lol-purchase-widget/v1/purchasable-item?inventoryType={kind}&itemId={id}")
    }
    pub fn track(event: &str, part: &str) -> String {
        format!("{EVENTS}/{event}/reward-track/{part}")
    }
}

/// 商城里能浏览的几类。礼包、经验加成、宝箱等组合商品仍在官方界面买。
pub const SHELVES: [&str; 5] = ["CHAMPION", "CHAMPION_SKIN", "SUMMONER_ICON", "WARD_SKIN", "EMOTE"];
/// 经典模式的皮肤编号段，正常模式用不了，不展示。
const CLASSIC_IDS: i64 = 10_000_000;

/// 登录后等这么久才去读商城，让大厅先画出来
pub(crate) const WARM_AFTER: Millis = 3_000;
const WARM_AGAIN: Millis = 20_000;
pub(crate) const WARM_TRIES: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimJob {
    Mission { id: String, groups: Vec<String> },
    Grant { id: String, reward_group_id: String, picks: Vec<String> },
    Track { event: String },
}

impl ClaimJob {
    pub fn key(&self) -> String {
        match self {
            ClaimJob::Mission { id, .. } => format!("mission:{id}"),
            ClaimJob::Grant { id, .. } => format!("grant:{id}"),
            ClaimJob::Track { event } => format!("track:{event}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Loot,
    Missions,
    Store,
}

/// 一次读取的状态，用来区分“正在读”“读失败”“确实没有”。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Load {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct Art {
    pub name: String,
    pub image: String,
    /// 皮肤的大幅原画，其他物品为空
    pub splash: String,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub items: Vec<TrackItem>,
    pub bonus: Vec<TrackItem>,
    pub xp: TrackXp,
}

#[derive(Default)]
pub struct Goods {
    /// 提前读商城：(什么时候, 还能试几次)
    pub(crate) warm: Option<(Millis, u8)>,
    pub loot: Vec<Loot>,
    pub recipes: HashMap<String, Vec<LootRecipe>>,
    pub missions: Vec<Mission>,
    pub grants: Vec<Grant>,
    pub events: Vec<EventEntry>,
    pub tracks: HashMap<String, Track>,
    pub catalog: Vec<CatalogItem>,
    /// 后台返回的钱包，键是币种
    pub wallet: Option<HashMap<String, i64>>,
    pub owned: HashMap<String, HashSet<i64>>,
    /// 只在下单期间使用，每次都重新读
    pub quotes: HashMap<(String, i64), Purchasable>,
    pub art: HashMap<String, Art>,
    pub load: HashMap<Section, Load>,
}

impl Goods {
    pub fn load(&self, section: Section) -> &Load {
        self.load.get(&section).unwrap_or(&Load::Idle)
    }

    fn opened(&self, section: Section) -> bool {
        *self.load(section) != Load::Idle
    }

    pub fn loot(&self, id: &str) -> Option<&Loot> {
        self.loot.iter().find(|l| l.loot_id == id)
    }

    pub fn stock(&self, id: &str) -> i64 {
        self.loot(id).map_or(0, |l| l.count)
    }

    /// 蓝色精萃用 `IP`，点券用 `RP`。读不到时返回空，绝不当作 0。
    pub fn balance(&self, currency: &str) -> Option<i64> {
        let wallet = self.wallet.as_ref()?;
        let keys: &[&str] = if currency == "IP" { &["lol_blue_essence", "IP"] } else { &["RP"] };
        keys.iter().find_map(|k| wallet.get(*k)).copied()
    }

    pub fn has(&self, kind: &str, id: i64) -> bool {
        self.owned.get(kind).is_some_and(|s| s.contains(&id))
    }

    pub fn offer(&self, kind: &str, id: i64) -> Option<&CatalogItem> {
        self.catalog.iter().find(|c| c.item_id == id && c.inventory_type == kind)
    }

    /// 可以直接点领取的数量，用在页签角标上。
    pub fn claimable(&self) -> usize {
        self.missions.iter().filter(|m| m.status == "SELECT_REWARDS").count()
            + self.grants.len()
            + self.events.iter().filter(|e| e.event_info.unclaimed_reward_count > 0).count()
    }
}

/// 名称统一在这里定，界面和确认框用同一份。
pub fn loot_name(goods: &Goods, id: &str) -> String {
    let own = goods.loot(id).map(|l| if l.localized_name.is_empty() { &l.item_desc } else { &l.localized_name });
    if let Some(name) = own.filter(|n| !n.is_empty()) {
        return name.clone();
    }
    let fixed = match id {
        "CURRENCY_champion" => "蓝色精萃",
        "CURRENCY_cosmetic" => "橙色精萃",
        "CURRENCY_mythic" => "神话精萃",
        "MATERIAL_key" => "海克斯科技钥匙",
        "MATERIAL_key_fragment" => "钥匙碎片",
        "CHEST_champion_mastery" => "英雄成就宝箱",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.into();
    }
    match loot_art(goods, id).map(|a| &a.name).filter(|n| !n.is_empty()) {
        Some(name) => clean(name),
        None => id.into(),
    }
}

/// 皮肤、守卫、表情的编号就在战利品编号末尾。
fn loot_art<'a>(goods: &'a Goods, id: &str) -> Option<&'a Art> {
    if let Some(found) = goods.art.get(&format!("loot:{id}")) {
        return Some(found);
    }
    let number = id.rsplit('_').next()?;
    let kind = match () {
        _ if id.starts_with("CHAMPION_SKIN") => "skin",
        _ if id.starts_with("WARD_SKIN") => "ward",
        _ if id.starts_with("EMOTE") => "emote",
        _ => return None,
    };
    goods.art.get(&format!("{kind}:{number}"))
}

/// 战利品图标。后台给的 `/fe/…` 路径用接口取不到（国服实测 404），换成静态资源里的同名图。
pub fn loot_image(goods: &Goods, id: &str) -> String {
    let own = goods.loot(id).map(|l| l.tile_path.as_str()).unwrap_or_default();
    if own.starts_with("/lol-game-data/") {
        return own.into();
    }
    if let Some(art) = loot_art(goods, id).filter(|a| !a.image.is_empty()) {
        return art.image.clone();
    }
    const ASSETS: &str = "/lol-game-data/assets/ASSETS/Loot/";
    match id {
        "CURRENCY_champion" => format!("{ASSETS}currency_champion.png"),
        "CURRENCY_cosmetic" => format!("{ASSETS}currency_cosmetic.png"),
        "CURRENCY_mythic" => format!("{ASSETS}Mythic_Essence_490px.png"),
        "MATERIAL_key" => format!("{ASSETS}hextechkey_490x490reward.png"),
        _ => own.rsplit('/').next().filter(|f| !f.is_empty()).map(|f| format!("{ASSETS}{f}")).unwrap_or_default(),
    }
}

pub fn offer_image(model: &Model, kind: &str, id: i64) -> String {
    let art = |k: &str| model.goods.art.get(&format!("{k}:{id}")).map(|a| a.image.clone()).unwrap_or_default();
    match kind {
        "CHAMPION" => art_or_icon(model, id),
        "CHAMPION_SKIN" => art("skin"),
        "WARD_SKIN" => art("ward"),
        "EMOTE" => art("emote"),
        "SUMMONER_ICON" => format!("/lol-game-data/assets/v1/profile-icons/{id}.jpg"),
        _ => String::new(),
    }
}

fn art_or_icon(model: &Model, champion: i64) -> String {
    let tile = model.goods.art.get(&format!("skin:{}", champion * 1000)).map(|a| a.image.clone());
    tile.or_else(|| model.champions.get(&champion).map(|c| c.square_portrait_path.clone())).unwrap_or_default()
}

pub fn offer_name(model: &Model, kind: &str, id: i64) -> String {
    let listed = model.goods.offer(kind, id).map(|c| c.name.clone()).filter(|n| !n.is_empty());
    let key = match kind {
        "CHAMPION" => return listed.unwrap_or_else(|| model.champion_name(id).to_string()),
        "CHAMPION_SKIN" => "skin",
        "WARD_SKIN" => "ward",
        _ => "emote",
    };
    listed.or_else(|| model.goods.art.get(&format!("{key}:{id}")).map(|a| a.name.clone())).unwrap_or_else(|| format!("编号 {id}"))
}

/// 现在的价格与原价。折扣只在起止时间内有效；时间看不懂时按原价显示，下单前还会再核一次。
pub fn price(item: &CatalogItem, currency: &str, epoch_ms: f64) -> Option<(i64, i64)> {
    let find = |list: &[CatalogPrice]| list.iter().find(|p| p.currency == currency).map(|p| p.cost);
    let full = find(&item.prices)?;
    let live = matches!((moment(&item.sale.start_date), moment(&item.sale.end_date)), (Some(a), Some(b)) if a <= epoch_ms && epoch_ms < b);
    Some((if live { find(&item.sale.prices).unwrap_or(full) } else { full }, full))
}

/// 毫秒数或 `2026-12-22T08:00:00.000Z` 这样的时间，换成毫秒。
pub fn moment(value: &Value) -> Option<f64> {
    if let Some(n) = value.as_f64() {
        // 秒和毫秒都见过
        return (n > 0.0).then_some(if n < 1e11 { n * 1000.0 } else { n });
    }
    let text = value.as_str()?;
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let time = part(11, 13).unwrap_or(0) * 3600 + part(14, 16).unwrap_or(0) * 60 + part(17, 19).unwrap_or(0);
    // 公历日期转天数（Howard Hinnant 的公开算法）
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some((days * 86_400 + time) as f64 * 1000.0)
}

/// 去掉标签和内部标记。
pub fn clean(text: &str) -> String {
    let (mut out, mut tag) = (String::with_capacity(text.len()), false);
    for c in text.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("(DNT)", "").replace("&nbsp;", " ").trim().to_string()
}

fn internal(text: &str) -> bool {
    text.to_ascii_uppercase().contains("DO NOT TRANSLATE")
}

impl Model {
    /// 商城目录有几兆，在大厅里悄悄先读好，点进去就是现成的。
    pub(crate) fn warm_store(&mut self, now: Millis, fx: &mut Effects) {
        let Some((_, tries)) = self.goods.warm.filter(|w| now >= w.0 && self.at_ease()) else { return };
        if !self.goods.catalog.is_empty() || tries == 0 {
            self.goods.warm = None;
            return;
        }
        // 刚登录时后台可能还没准备好，会报错或给空目录，过会儿再试
        self.goods.warm = Some((now + WARM_AGAIN, tries - 1));
        if *self.goods.load(Section::Store) != Load::Loading {
            self.load_section(Section::Store, fx);
        }
    }

    pub(crate) fn warm_wake(&self) -> Option<Millis> {
        self.goods.warm.filter(|_| self.at_ease()).map(|w| w.0)
    }

    pub(crate) fn load_section(&mut self, section: Section, fx: &mut Effects) {
        // 目录正在路上就不再要一份
        let coming = section == Section::Store && *self.goods.load(section) == Load::Loading;
        let bare = section == Section::Store && self.goods.catalog.is_empty();
        // 已经有内容时悄悄刷新，不闪“正在读取”
        if *self.goods.load(section) != Load::Ready || bare {
            self.goods.load.insert(section, Load::Loading);
        }
        let mut need = |uris: &[&str], this: &Self| uris.iter().for_each(|u| this.fetch(u, fx));
        match section {
            Section::Loot => need(&[uri::LOOT], self),
            Section::Missions => need(&[uri::MISSIONS, uri::GRANTS, uri::EVENTS], self),
            Section::Store => {
                need(&[uri::WALLET], self);
                SHELVES.iter().for_each(|kind| need(&[&uri::owned(kind)], self));
                // 目录很大，一次连接只读一次；价格在下单前会单独核对
                if bare && !coming {
                    need(&[uri::CATALOG], self);
                } else if !bare {
                    self.goods.load.insert(section, Load::Ready);
                }
            }
        }
        for (u, kind) in [(slim::LOOT, "loot:"), (slim::WARDS, "ward:"), (slim::EMOTES, "emote:")] {
            if !self.goods.art.keys().any(|k| k.starts_with(kind)) {
                self.fetch(u, fx);
            }
        }
    }

    /// 命中返回真。`data` 为空表示被删除或 404。
    pub(crate) fn goods_resource(
        &mut self,
        u: &str,
        data: &mut Option<Value>,
        fetched: bool,
        now: Millis,
        fx: &mut Effects,
    ) -> bool {
        let g = &mut self.goods;
        let list = |data: &mut Option<Value>| data.take().unwrap_or_default();
        match u {
            slim::SKINS | slim::LOOT | slim::WARDS | slim::EMOTES => {
                for a in parse_list::<ArtEntry>(list(data)) {
                    g.art.insert(a.key, Art { name: a.name, image: a.image, splash: a.splash });
                }
            }
            uri::LOOT if fetched || g.opened(Section::Loot) => {
                let map = data.take().and_then(|d| if let Value::Object(m) = d { Some(m) } else { None }).unwrap_or_default();
                g.loot = parse_list(Value::Array(map.into_iter().map(|(_, v)| v).collect()));
                g.loot.retain(|l| l.count > 0 && !l.loot_id.is_empty());
                g.loot.sort_by(|a, b| (b.value, &a.loot_id).cmp(&(a.value, &b.loot_id)));
                g.load.insert(Section::Loot, Load::Ready);
            }
            uri::MISSIONS if fetched || g.opened(Section::Missions) => {
                g.missions = parse_list(list(data));
                g.missions.retain(|m| !internal(&m.title) && !internal(&m.description));
                g.load.insert(Section::Missions, Load::Ready);
            }
            uri::GRANTS_PUSH => {
                if g.opened(Section::Missions) {
                    self.fetch(uri::GRANTS, fx);
                }
            }
            uri::GRANTS => {
                g.grants = parse_list(list(data));
                g.grants.retain(|g| g.info.status == "PENDING_SELECTION");
            }
            uri::EVENTS if fetched || g.opened(Section::Missions) => {
                g.events = parse_list(list(data));
                g.events.retain(|e| {
                    !matches!(e.event_info.event_type.as_str(), "kActivityCenterMilestones" | "kDemaciaPass")
                        && !internal(&e.event_info.event_name)
                });
            }
            uri::WALLET_PUSH => {
                if g.opened(Section::Store) {
                    self.fetch(uri::WALLET, fx);
                }
            }
            uri::WALLET => {
                g.wallet = data
                    .take()
                    .and_then(|d| Some(d.as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect()));
            }
            uri::CATALOG => {
                g.catalog = parse_list(list(data));
                g.catalog.retain(|c| c.item_id < CLASSIC_IDS && SHELVES.contains(&c.inventory_type.as_str()));
                g.load.insert(Section::Store, Load::Ready);
            }
            _ => return self.goods_child(u, data, now),
        }
        true
    }

    fn goods_child(&mut self, u: &str, data: &mut Option<Value>, now: Millis) -> bool {
        let g = &mut self.goods;
        if let Some(id) = u.strip_prefix(uri::RECIPES) {
            g.recipes.insert(id.into(), parse_list(data.take().unwrap_or_default()));
        } else if let Some(kind) = SHELVES.iter().find(|k| u == uri::owned(k)) {
            let items: Vec<InventoryItem> = parse_list(data.take().unwrap_or_default());
            g.owned.insert(kind.to_string(), items.into_iter().filter(|i| i.owned).map(|i| i.item_id).collect());
        } else if let Some((event, part)) =
            u.strip_prefix(uri::EVENTS).and_then(|r| r.strip_prefix('/')).and_then(|r| r.split_once("/reward-track/"))
        {
            let track = g.tracks.entry(event.into()).or_default();
            let options = |list: Vec<TrackItem>| -> Vec<TrackItem> {
                let mut list = list;
                list.iter_mut().for_each(|i| i.reward_options.retain(|r| !internal(&r.reward_name)));
                list
            };
            match part {
                "items" => track.items = options(parse_list(data.take().unwrap_or_default())),
                "bonus-items" => track.bonus = options(parse_list(data.take().unwrap_or_default())),
                _ => {
                    let xp = self.take(data.take(), now).unwrap_or_default();
                    self.goods.tracks.entry(event.into()).or_default().xp = xp;
                }
            }
        } else if u.starts_with("/lol-purchase-widget/v1/purchasable-item") {
            if let Some(found) = self.take::<Purchasable>(data.take(), now) {
                self.goods.quotes.insert((found.item.inventory_type.clone(), found.item.item_id), found);
            }
        } else {
            return false;
        }
        true
    }

    /// 读取失败。返回真表示是这几块的资源。
    pub(crate) fn goods_failed(&mut self, u: &str, why: String) {
        let section = match u {
            uri::LOOT => Section::Loot,
            uri::MISSIONS => Section::Missions,
            uri::CATALOG => Section::Store,
            _ => return,
        };
        // 已经有内容时刷新失败，保留旧内容
        if *self.goods.load(section) != Load::Ready {
            self.goods.load.insert(section, Load::Failed(why));
        }
    }

    /// 做完一件事后要刷新的地址。
    pub(crate) fn deal_reads(kind: &DealKind) -> Vec<String> {
        match kind {
            DealKind::Craft { picks, .. } => vec![uri::LOOT.into(), format!("{}{}", uri::RECIPES, picks[0])],
            DealKind::Buy { kind, id, .. } => vec![uri::WALLET.into(), uri::owned(kind), uri::purchasable(kind, *id)],
            DealKind::Mission { .. } => vec![uri::MISSIONS.into()],
            DealKind::Grant { .. } => vec![uri::GRANTS.into()],
            DealKind::Track { event } => {
                vec![uri::EVENTS.into(), uri::track(event, "items"), uri::track(event, "bonus-items")]
            }
        }
    }

    /// 列出全部已达成且无多选歧义的可直接领取项（固定任务奖励、固定待选奖励、通行证已解锁奖励）。
    /// 多选一奖励（可选项数量超过上限）绝不自动选中，留给用户手动挑选。
    pub fn unambiguous_claims(&self) -> Vec<ClaimJob> {
        let mut jobs = Vec::new();
        for g in &self.goods.grants {
            if g.info.status != "PENDING_SELECTION" || g.reward_group.id.is_empty() {
                continue;
            }
            let max = g.reward_group.selection_strategy_config.max_selections_allowed.max(1) as usize;
            let picks: Vec<String> = g.reward_group.rewards.iter().map(|r| r.id.clone()).filter(|id| !id.is_empty()).collect();
            if !picks.is_empty() && picks.len() <= max {
                jobs.push(ClaimJob::Grant { id: g.info.id.clone(), reward_group_id: g.reward_group.id.clone(), picks });
            }
        }
        for m in &self.goods.missions {
            if m.status != "SELECT_REWARDS" {
                continue;
            }
            let max = m.reward_strategy.select_max_group_count.max(1) as usize;
            let mut groups: Vec<String> = Vec::new();
            for r in &m.rewards {
                if !r.reward_group.is_empty() && !groups.contains(&r.reward_group) {
                    groups.push(r.reward_group.clone());
                }
            }
            if !groups.is_empty() && groups.len() <= max {
                jobs.push(ClaimJob::Mission { id: m.id.clone(), groups });
            }
        }
        for e in &self.goods.events {
            if !self.track_ready(&e.event_id).is_empty() || e.event_info.unclaimed_reward_count > 0 {
                jobs.push(ClaimJob::Track { event: e.event_id.clone() });
            }
        }
        jobs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sale_price_only_inside_its_window() {
        let item = CatalogItem {
            prices: vec![CatalogPrice { currency: "RP".into(), cost: 4500 }],
            sale: CatalogSale {
                start_date: json!("2026-12-20T08:00:00.000Z"),
                end_date: json!("2026-12-24T08:00:00.000Z"),
                prices: vec![CatalogPrice { currency: "RP".into(), cost: 2250 }],
            },
            ..Default::default()
        };
        let at = |s: &str| moment(&json!(s)).unwrap();
        assert_eq!(price(&item, "RP", at("2026-12-22T00:00:00Z")), Some((2250, 4500)));
        assert_eq!(price(&item, "RP", at("2026-12-25T00:00:00Z")), Some((4500, 4500)));
        assert_eq!(price(&item, "IP", at("2026-12-22T00:00:00Z")), None);
    }

    #[test]
    fn moments() {
        assert_eq!(moment(&json!("1970-01-02T00:00:01Z")), Some(86_401_000.0));
        assert_eq!(moment(&json!("2026-12-22T00:00:00Z")), Some(1_797_897_600_000.0));
        assert_eq!(moment(&json!(1_797_897_600_i64)), Some(1_797_897_600_000.0));
        assert_eq!(moment(&json!("")), None);
    }

    #[test]
    fn fe_paths_are_rewritten() {
        let mut g = Goods::default();
        g.loot.push(Loot {
            loot_id: "CHEST_96".into(),
            count: 1,
            tile_path: "/fe/lol-loot/assets/loot_item_icons/chest_96.png".into(),
            ..Default::default()
        });
        assert_eq!(loot_image(&g, "CHEST_96"), "/lol-game-data/assets/ASSETS/Loot/chest_96.png");
        g.art.insert(
            "loot:CHEST_96".into(),
            Art { name: "荣誉魔法引擎".into(), image: "/lol-game-data/assets/x.png".into(), ..Default::default() },
        );
        assert_eq!(loot_image(&g, "CHEST_96"), "/lol-game-data/assets/x.png");
        assert_eq!(loot_name(&g, "CHEST_96"), "荣誉魔法引擎");
    }

    #[test]
    fn strips_markup() {
        assert_eq!(clean("完成<b>3</b>局(DNT)"), "完成3局");
    }

    #[test]
    fn unambiguous_claims_skips_multi_choice_and_keeps_fixed_rewards() {
        let mut m = Model::default();
        // 固定单组任务 -> 自动纳入一键领取
        m.goods.missions.push(Mission {
            id: "m-fixed".into(),
            status: "SELECT_REWARDS".into(),
            reward_strategy: MissionStrategy { select_max_group_count: 1, ..Default::default() },
            rewards: vec![MissionReward { reward_group: "g1".into(), ..Default::default() }],
            ..Default::default()
        });
        // 二选一任务 -> 有歧义，绝不自动领取
        m.goods.missions.push(Mission {
            id: "m-choice".into(),
            status: "SELECT_REWARDS".into(),
            reward_strategy: MissionStrategy { select_max_group_count: 1, ..Default::default() },
            rewards: vec![
                MissionReward { reward_group: "g1".into(), ..Default::default() },
                MissionReward { reward_group: "g2".into(), ..Default::default() },
            ],
            ..Default::default()
        });
        // 固定单奖 grant -> 自动纳入
        m.goods.grants.push(Grant {
            info: GrantInfo { id: "grant-fixed".into(), status: "PENDING_SELECTION".into(), ..Default::default() },
            reward_group: GrantGroup {
                id: "rg-fixed".into(),
                selection_strategy_config: GrantLimit { max_selections_allowed: 1, min_selections_allowed: 1 },
                rewards: vec![GrantReward { id: "r1".into(), ..Default::default() }],
                ..Default::default()
            },
        });
        // 三选一 grant -> 有歧义，绝不自动领取
        m.goods.grants.push(Grant {
            info: GrantInfo { id: "grant-choice".into(), status: "PENDING_SELECTION".into(), ..Default::default() },
            reward_group: GrantGroup {
                id: "rg-choice".into(),
                selection_strategy_config: GrantLimit { max_selections_allowed: 1, min_selections_allowed: 1 },
                rewards: vec![
                    GrantReward { id: "a".into(), ..Default::default() },
                    GrantReward { id: "b".into(), ..Default::default() },
                ],
                ..Default::default()
            },
        });
        // 通行证活动有未领奖励 -> 自动纳入
        m.goods.events.push(EventEntry {
            event_id: "ev-1".into(),
            event_info: EventInfo { unclaimed_reward_count: 2, ..Default::default() },
        });
        let jobs = m.unambiguous_claims();
        assert_eq!(
            jobs,
            vec![
                ClaimJob::Grant { id: "grant-fixed".into(), reward_group_id: "rg-fixed".into(), picks: vec!["r1".into()] },
                ClaimJob::Mission { id: "m-fixed".into(), groups: vec!["g1".into()] },
                ClaimJob::Track { event: "ev-1".into() },
            ]
        );
    }
}
