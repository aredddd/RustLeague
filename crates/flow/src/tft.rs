//! 云顶之弈装扮（小小英雄、棋盘、进攻特效）读取与切换。
//!
//! 真实 LCU 存在两套并存契约，这里做双向容错兼容：
//! - 静态清单：`/lol-game-data/assets/v1/{companions,tftmapskins,tftdamageskins}.json`（经 `lcu::slim` 瘦身）
//! - 拥有清单：`/lol-inventory/v1/inventory?inventoryTypes=["COMPANION"|"TFT_MAP_SKIN"|"TFT_DAMAGE_SKIN"]`
//! - 当前装备：优先读 `/lol-loadouts/v4/loadouts/scope/account`，并兼容 `/lol-cosmetics/v1/selection/{companion,tft-map-skin,tft-damage-skin}`
//! - 切换装备：优先 `PUT /lol-loadouts/v4/loadouts/{id}`（保留原 loadout 内全部其他槽位，绝不误清），
//!   若该接口被拒绝或不可用则自动降级一次走 `PUT /lol-cosmetics/v1/selection/{...}`。

use std::collections::{HashMap, HashSet};

use lcu::{
    Method,
    json::parse_list,
    slim,
    types::{InventoryItem, TftCosmetic},
};
use serde_json::{Map, Value, json};

use crate::{
    Millis,
    model::{Effect, Effects, Model},
    ops::OpKey,
};

pub mod uri {
    pub const LOADOUTS_ACCOUNT: &str = "/lol-loadouts/v4/loadouts/scope/account";
    pub const LOADOUTS_PREFIX: &str = "/lol-loadouts/v4/loadouts";
    pub const SELECTION_PREFIX: &str = "/lol-cosmetics/v1/selection/";

    pub fn owned(kind: &str) -> String {
        format!("/lol-inventory/v1/inventory?inventoryTypes=%5B%22{kind}%22%5D")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TftSlot {
    Companion,
    MapSkin,
    DamageSkin,
}

impl TftSlot {
    pub const ALL: [Self; 3] = [Self::Companion, Self::MapSkin, Self::DamageSkin];

    pub const fn index(self) -> usize {
        match self {
            Self::Companion => 0,
            Self::MapSkin => 1,
            Self::DamageSkin => 2,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Companion => "小小英雄",
            Self::MapSkin => "棋盘",
            Self::DamageSkin => "进攻特效",
        }
    }

    pub const fn op_label(self) -> &'static str {
        match self {
            Self::Companion => "更换小小英雄",
            Self::MapSkin => "更换棋盘",
            Self::DamageSkin => "更换进攻特效",
        }
    }

    pub const fn inventory_type(self) -> &'static str {
        match self {
            Self::Companion => "COMPANION",
            Self::MapSkin => "TFT_MAP_SKIN",
            Self::DamageSkin => "TFT_DAMAGE_SKIN",
        }
    }

    pub const fn loadout_key(self) -> &'static str {
        match self {
            Self::Companion => "COMPANION_SLOT",
            Self::MapSkin => "TFT_MAP_SKIN_SLOT",
            Self::DamageSkin => "TFT_DAMAGE_SKIN_SLOT",
        }
    }

    pub const fn selection_uri(self) -> &'static str {
        match self {
            Self::Companion => "/lol-cosmetics/v1/selection/companion",
            Self::MapSkin => "/lol-cosmetics/v1/selection/tft-map-skin",
            Self::DamageSkin => "/lol-cosmetics/v1/selection/tft-damage-skin",
        }
    }

    pub const fn catalog_uri(self) -> &'static str {
        match self {
            Self::Companion => slim::TFT_COMPANIONS,
            Self::MapSkin => slim::TFT_MAP_SKINS,
            Self::DamageSkin => slim::TFT_DAMAGE_SKINS,
        }
    }

    pub fn owned_uri(self) -> String {
        uri::owned(self.inventory_type())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingEquip {
    pub slot: TftSlot,
    pub item_id: i64,
    pub via_loadouts: bool,
}

#[derive(Default)]
pub struct TftLoadout {
    loaded: bool,
    loadout_id: Option<String>,
    loadout_name: String,
    raw_loadout: Map<String, Value>,
    nested_slots: bool,
    catalog: [Vec<TftCosmetic>; 3],
    catalog_done: [bool; 3],
    owned: [Option<HashSet<i64>>; 3],
    selected: [Option<i64>; 3],
    /// 若当前装备接口先返回了 contentId 而静态目录尚未到位，暂存待目录到齐后反查 itemId
    selected_content: [Option<String>; 3],
    pub(crate) pending: HashMap<u64, PendingEquip>,
}

impl TftLoadout {
    /// 断线/换号时清空与账号绑定的状态，保留静态清单免重复拉取。
    pub(crate) fn clear_live(&mut self) {
        self.loaded = false;
        self.loadout_id = None;
        self.loadout_name.clear();
        self.raw_loadout.clear();
        self.nested_slots = false;
        self.owned = Default::default();
        self.selected = Default::default();
        self.selected_content = Default::default();
        self.pending.clear();
    }

    pub fn selected(&self, slot: TftSlot) -> Option<i64> {
        self.selected[slot.index()]
    }

    pub fn has_account_loadout(&self) -> bool {
        self.loadout_id.is_some()
    }

    pub fn equipped(&self, slot: TftSlot) -> Option<&TftCosmetic> {
        let id = self.selected[slot.index()]?;
        self.catalog[slot.index()].iter().find(|c| c.item_id == id)
    }

    pub fn loading(&self, slot: TftSlot) -> bool {
        let i = slot.index();
        self.loaded && (!self.catalog_done[i] || self.owned[i].is_none())
    }

    /// 该槽位当前可用的全部已拥有装扮（按稳定顺序排列，点击切换时列表不跳动）。
    pub fn owned_items(&self, slot: TftSlot) -> Vec<&TftCosmetic> {
        let i = slot.index();
        let selected = self.selected[i];
        let owned = self.owned[i].as_ref();
        let mut list: Vec<&TftCosmetic> = self.catalog[i]
            .iter()
            .filter(|c| Some(c.item_id) == selected || owned.is_some_and(|set| set.contains(&c.item_id)))
            .collect();
        // 某些新号或接口暂未返回默认项时，若目录已到且库存为空，保底展示首项
        if list.is_empty()
            && owned.is_some_and(HashSet::is_empty)
            && let Some(first) = self.catalog[i].first()
        {
            list.push(first);
        }
        list.sort_by(|a, b| {
            a.group_name
                .cmp(&b.group_name)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.level.cmp(&b.level))
                .then_with(|| a.item_id.cmp(&b.item_id))
        });
        list
    }

    fn apply_loadouts(&mut self, value: &Value) {
        let candidates: Vec<&Value> = if let Some(arr) = value.as_array() {
            arr.iter().collect()
        } else if let Some(arr) = value.get("loadouts").and_then(Value::as_array) {
            arr.iter().collect()
        } else if value.is_object() {
            vec![value]
        } else {
            return;
        };
        let chosen = candidates
            .iter()
            .copied()
            .find(|entry| {
                let slots = extract_slots_map(entry);
                slots.is_some_and(|(m, _)| TftSlot::ALL.iter().any(|s| m.contains_key(s.loadout_key())))
            })
            .or_else(|| {
                candidates.iter().copied().find(|entry| {
                    entry.get("name").and_then(Value::as_str).is_some_and(|n| n.to_ascii_uppercase().contains("TFT"))
                })
            });
        let Some(entry) = chosen else { return };
        if let Some(id) = entry.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.loadout_id = Some(id.to_string());
        }
        if let Some(name) = entry.get("name").and_then(Value::as_str) {
            self.loadout_name = name.to_string();
        }
        if let Some((slots, nested)) = extract_slots_map(entry) {
            self.raw_loadout = slots.clone();
            self.nested_slots = nested;
            for slot in TftSlot::ALL {
                if let Some(item) = slots.get(slot.loadout_key()) {
                    self.apply_selection_value(slot, item);
                }
            }
        }
    }

    fn apply_selection_value(&mut self, slot: TftSlot, value: &Value) {
        let i = slot.index();
        if let Some(id) = parse_item_id(value) {
            self.selected[i] = Some(id);
            self.selected_content[i] = None;
            return;
        }
        if let Some(cid) = value.get("contentId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            if let Some(found) = self.catalog[i].iter().find(|c| c.content_id == cid) {
                self.selected[i] = Some(found.item_id);
                self.selected_content[i] = None;
            } else {
                self.selected_content[i] = Some(cid.to_string());
            }
        }
    }

    fn resolve_pending_content(&mut self, slot: TftSlot) {
        let i = slot.index();
        let Some(cid) = self.selected_content[i].as_deref() else { return };
        if let Some(found) = self.catalog[i].iter().find(|c| c.content_id == cid) {
            self.selected[i] = Some(found.item_id);
            self.selected_content[i] = None;
        }
    }

    fn slot_entry(&self, slot: TftSlot, item_id: i64) -> Value {
        let mut entry = Map::new();
        entry.insert("itemId".into(), json!(item_id));
        entry.insert("inventoryType".into(), json!(slot.inventory_type()));
        if let Some(item) = self.catalog[slot.index()].iter().find(|c| c.item_id == item_id)
            && !item.content_id.is_empty()
        {
            entry.insert("contentId".into(), json!(item.content_id));
        }
        Value::Object(entry)
    }

    fn build_loadout_put(&self, slot: TftSlot, item_id: i64) -> Option<(String, Value)> {
        let id = self.loadout_id.as_ref()?;
        let mut slots = self.raw_loadout.clone();
        // 叠加尚未回包的同账号其他槽位切换，避免连续快切小小英雄/棋盘/进攻特效时互相覆盖
        for other in self.pending.values() {
            if other.slot != slot {
                slots.insert(other.slot.loadout_key().into(), self.slot_entry(other.slot, other.item_id));
            }
        }
        slots.insert(slot.loadout_key().into(), self.slot_entry(slot, item_id));
        let loadout_field = if self.nested_slots { json!({ "slots": Value::Object(slots) }) } else { Value::Object(slots) };
        let body = json!({
            "id": id,
            "name": if self.loadout_name.is_empty() { "TFT_ACCOUNT_LOADOUT" } else { self.loadout_name.as_str() },
            "loadout": loadout_field,
        });
        Some((format!("{}/{id}", uri::LOADOUTS_PREFIX), body))
    }

    fn record_equipped_locally(&mut self, slot: TftSlot, item_id: i64) {
        self.selected[slot.index()] = Some(item_id);
        let entry = self.slot_entry(slot, item_id);
        self.raw_loadout.insert(slot.loadout_key().into(), entry);
    }
}

fn extract_slots_map(entry: &Value) -> Option<(&Map<String, Value>, bool)> {
    let loadout = entry.get("loadout")?.as_object()?;
    if let Some(nested) = loadout.get("slots").and_then(Value::as_object) { Some((nested, true)) } else { Some((loadout, false)) }
}

fn parse_item_id(value: &Value) -> Option<i64> {
    let as_id = |v: &Value| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()));
    as_id(value).or_else(|| value.get("itemId").and_then(as_id)).or_else(|| value.get("id").and_then(as_id)).filter(|&id| id > 0)
}

impl Model {
    /// 进入云顶之弈房间时按需拉取装扮清单、拥有列表与当前装备，绝不拖累召唤师峡谷/大乱斗启动。
    pub(crate) fn ensure_tft(&mut self, fx: &mut Effects) {
        let is_tft = self.lobby.as_ref().is_some_and(|l| crate::room::is_tft_config(&l.game_config));
        if !is_tft || !self.connected {
            return;
        }
        if !self.tft.loaded {
            self.tft.loaded = true;
            for slot in TftSlot::ALL {
                if self.tft.catalog[slot.index()].is_empty() {
                    self.fetch(slot.catalog_uri(), fx);
                }
                self.fetch(&slot.owned_uri(), fx);
            }
        }
        self.fetch(uri::LOADOUTS_ACCOUNT, fx);
        for slot in TftSlot::ALL {
            self.fetch(slot.selection_uri(), fx);
        }
    }

    pub(crate) fn tft_resource(&mut self, u: &str, data: Option<&Value>) -> bool {
        if u == uri::LOADOUTS_ACCOUNT || u.starts_with(uri::LOADOUTS_PREFIX) {
            if let Some(value) = data {
                self.tft.apply_loadouts(value);
            }
            return true;
        }
        for slot in TftSlot::ALL {
            if u == slot.catalog_uri() {
                self.tft.catalog_done[slot.index()] = true;
                if let Some(value) = data {
                    self.tft.catalog[slot.index()] = parse_list(value.clone());
                    self.tft.resolve_pending_content(slot);
                }
                return true;
            }
            if u == slot.selection_uri() {
                if let Some(value) = data {
                    self.tft.apply_selection_value(slot, value);
                }
                return true;
            }
            if u == slot.owned_uri() {
                let items: Vec<InventoryItem> = data.map(|v| parse_list(v.clone())).unwrap_or_default();
                let owned: HashSet<i64> = items.into_iter().filter(|i| i.item_id > 0).map(|i| i.item_id).collect();
                self.tft.owned[slot.index()] = Some(owned);
                return true;
            }
        }
        false
    }

    pub(crate) fn equip_tft(&mut self, slot: TftSlot, item_id: i64, now: Millis, fx: &mut Effects) {
        if item_id <= 0 || self.tft.selected(slot) == Some(item_id) {
            return;
        }
        let key = OpKey::TftCosmetic(slot);
        if !self.connected {
            self.error(format!("{}失败：没有连上客户端", key.label()), now);
            return;
        }
        let Some(op) = self.ops.begin(key, now) else { return };
        let (path, body, via_loadouts) = match self.tft.build_loadout_put(slot, item_id) {
            Some((path, body)) => (path, body, true),
            None => (slot.selection_uri().to_string(), json!(item_id), false),
        };
        self.tft.pending.insert(op, PendingEquip { slot, item_id, via_loadouts });
        fx.push(Effect::Send { op, method: Method::Put, path, body: Some(body) });
    }

    /// 处理云顶装扮切换结果：若 `lol-loadouts/v4` 被拒绝则自动降级到 `lol-cosmetics/v1/selection/*` 重试一次。
    pub(crate) fn tft_sent(&mut self, op: u64, ok: bool, now: Millis, fx: &mut Effects) -> bool {
        let Some(pending) = self.tft.pending.remove(&op) else { return false };
        if ok {
            self.tft.record_equipped_locally(pending.slot, pending.item_id);
            self.fetch(uri::LOADOUTS_ACCOUNT, fx);
            self.fetch(pending.slot.selection_uri(), fx);
            return true;
        }
        if pending.via_loadouts {
            let key = OpKey::TftCosmetic(pending.slot);
            if let Some(retry_op) = self.ops.begin(key, now) {
                self.tft.pending.insert(retry_op, PendingEquip { via_loadouts: false, ..pending });
                fx.push(Effect::Send {
                    op: retry_op,
                    method: Method::Put,
                    path: pending.slot.selection_uri().to_string(),
                    body: Some(json!(pending.item_id)),
                });
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadouts_put_preserves_unrelated_slots_and_updates_target() {
        let mut tft = TftLoadout::default();
        tft.catalog[TftSlot::Companion.index()] = vec![TftCosmetic {
            item_id: 30002,
            content_id: "cid-2".into(),
            name: "胖胖龙".into(),
            loadouts_icon: "/a.png".into(),
            level: 2,
            group_name: "胖胖龙".into(),
        }];
        tft.apply_loadouts(&json!([{
            "id": "acc-1",
            "name": "TFT_ACCOUNT_LOADOUT",
            "loadout": {
                "COMPANION_SLOT": { "itemId": 30001, "inventoryType": "COMPANION" },
                "TFT_MAP_SKIN_SLOT": { "itemId": 1001, "inventoryType": "TFT_MAP_SKIN" },
                "EMOTE_WHEEL_TOP": { "itemId": 999, "inventoryType": "EMOTE" }
            }
        }]));
        assert_eq!(tft.selected(TftSlot::Companion), Some(30001));
        assert_eq!(tft.selected(TftSlot::MapSkin), Some(1001));

        let (path, body) = tft.build_loadout_put(TftSlot::Companion, 30002).unwrap();
        assert_eq!(path, "/lol-loadouts/v4/loadouts/acc-1");
        assert_eq!(body["loadout"]["COMPANION_SLOT"]["itemId"], 30002);
        assert_eq!(body["loadout"]["COMPANION_SLOT"]["contentId"], "cid-2");
        assert_eq!(body["loadout"]["TFT_MAP_SKIN_SLOT"]["itemId"], 1001);
        assert_eq!(body["loadout"]["EMOTE_WHEEL_TOP"]["itemId"], 999, "绝不破坏无关槽位");
    }

    #[test]
    fn resolves_content_id_selection_once_catalog_arrives() {
        let mut tft = TftLoadout::default();
        tft.apply_selection_value(TftSlot::MapSkin, &json!({ "contentId": "arena-dragon" }));
        assert_eq!(tft.selected(TftSlot::MapSkin), None);
        tft.catalog[TftSlot::MapSkin.index()] = vec![TftCosmetic {
            item_id: 1003,
            content_id: "arena-dragon".into(),
            name: "神龙之境".into(),
            loadouts_icon: "/m.png".into(),
            level: 0,
            group_name: String::new(),
        }];
        tft.resolve_pending_content(TftSlot::MapSkin);
        assert_eq!(tft.selected(TftSlot::MapSkin), Some(1003));
    }
}
