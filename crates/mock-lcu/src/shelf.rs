//! 模拟的战利品、任务、活动和商城。响应结构照国服实测与公开接口文档，数值是虚构的。

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::data;

pub const LOOT: &str = "/lol-loot/v1/player-loot-map";
pub const MISSIONS: &str = "/lol-missions/v1/missions";
pub const GRANTS: &str = "/lol-rewards/v1/grants";
pub const EVENTS: &str = "/lol-event-hub/v1/events";
pub const EVENT: &str = "season-3-act-2";
const DAY: f64 = 86_400_000.0;

pub struct Shelf {
    loot: BTreeMap<String, Value>,
    owned: HashMap<String, HashSet<i64>>,
    pub rp: i64,
    /// 测试开关：涨价后的倍率（百分比）
    pub price: i64,
    /// 测试开关：单件报价接口像某些服务器那样不存在
    pub no_quote: bool,
    missions: Vec<Value>,
    grants: Vec<Value>,
    track: Vec<Value>,
    bonus: Vec<Value>,
    catalog: Vec<Value>,
    rolls: i64,
    now: f64,
}

fn iso(ms: f64) -> String {
    let secs = (ms / 1000.0) as i64;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rest / 3600, rest / 60 % 60, rest % 60)
}

fn loot(id: &str, kind: &str, category: &str, count: i64, desc: &str) -> Value {
    json!({
        "lootId": id, "lootName": id, "type": kind, "displayCategories": category, "count": count, "itemDesc": desc, "localizedName": "",
        "localizedDescription": "", "itemStatus": "NONE", "redeemableStatus": "NOT_REDEEMABLE", "rarity": "DEFAULT", "value": 0, "disenchantValue": 0,
        "disenchantLootName": "", "upgradeEssenceName": "", "upgradeEssenceValue": 0, "upgradeLootName": "", "storeItemId": 0, "tags": "",
        "tilePath": format!("/fe/lol-loot/assets/loot_item_icons/{}.png", id.to_lowercase()), "splashPath": "", "isNew": false, "isRental": false
    })
}

fn champion_shard(id: i64, count: i64, value: i64, owned: bool) -> Value {
    let mut l = loot(&format!("CHAMPION_RENTAL_{id}"), "CHAMPION_RENTAL", "CHAMPION", count, &data::champion_title(id));
    l["tilePath"] = json!(data::art_path(id * 1000, "tile"));
    l["value"] = json!(value);
    l["disenchantValue"] = json!(value / 5);
    l["upgradeEssenceName"] = json!("CURRENCY_champion");
    l["upgradeEssenceValue"] = json!(value * 3 / 5);
    l["upgradeLootName"] = json!(format!("CHAMPION_{id}"));
    l["redeemableStatus"] = json!(if owned { "ALREADY_OWNED" } else { "REDEEMABLE_RENTAL" });
    l["storeItemId"] = json!(id);
    l
}

fn skin_shard(id: i64, value: i64, rarity: &str, status: &str) -> Value {
    let mut l = loot(&format!("CHAMPION_SKIN_RENTAL_{id}"), "SKIN_RENTAL", "SKIN", 1, &data::skin_name(id));
    l["tilePath"] = json!(data::art_path(id, "tile"));
    l["value"] = json!(value);
    l["rarity"] = json!(rarity);
    l["disenchantValue"] = json!(value / 5);
    l["upgradeEssenceName"] = json!("CURRENCY_cosmetic");
    l["upgradeEssenceValue"] = json!(value * 7 / 9);
    l["upgradeLootName"] = json!(format!("CHAMPION_SKIN_{id}"));
    l["redeemableStatus"] = json!(status);
    l["storeItemId"] = json!(id);
    l["parentStoreItemId"] = json!(id / 1000);
    l
}

fn recipe(name: &str, kind: &str, slots: &[(&[String], i64)], outputs: &[(&str, i64)], text: &str) -> Value {
    json!({
        "recipeName": name, "type": kind, "description": text, "contextMenuText": text, "displayCategories": "", "crafterName": kind.to_lowercase(),
        "slots": slots.iter().enumerate().map(|(i, (ids, q))| json!({ "slotNumber": i, "lootIds": ids, "quantity": q, "tags": "" })).collect::<Vec<_>>(),
        "outputs": outputs.iter().map(|(id, q)| json!({ "lootName": id, "quantity": q })).collect::<Vec<_>>()
    })
}

impl Shelf {
    pub fn new(now: f64) -> Self {
        let list = [
            loot("CURRENCY_champion", "CURRENCY", "", 14_260, ""),
            loot("CURRENCY_cosmetic", "CURRENCY", "", 1_880, ""),
            loot("CURRENCY_mythic", "CURRENCY", "", 35, ""),
            loot("MATERIAL_key", "MATERIAL", "", 2, ""),
            loot("MATERIAL_key_fragment", "MATERIAL", "", 7, ""),
            loot("CHEST_generic", "CHEST", "CHEST", 3, ""),
            loot("CHEST_224", "CHEST", "CHEST", 1, ""),
            loot("CHEST_96", "CHEST", "CHEST", 2, ""),
            champion_shard(266, 1, 4800, false),
            champion_shard(157, 2, 6300, true),
            champion_shard(99, 1, 3150, true),
            champion_shard(235, 1, 6300, false),
            champion_shard(64, 1, 4800, false),
            skin_shard(103015, 1350, "EPIC", "REDEEMABLE_RENTAL"),
            skin_shard(86013, 1820, "LEGENDARY", "REDEEMABLE_RENTAL"),
            skin_shard(222004, 1350, "EPIC", "REDEEMABLE_RENTAL"),
            skin_shard(21004, 975, "DEFAULT", "ALREADY_OWNED"),
            skin_shard(92004, 975, "DEFAULT", "REDEEMABLE_RENTAL"),
            skin_shard(238003, 750, "DEFAULT", "CHAMPION_NOT_OWNED"),
            skin_shard(412002, 750, "DEFAULT", "REDEEMABLE_RENTAL"),
        ];
        let mut owned: HashMap<String, HashSet<i64>> = HashMap::new();
        let champs: Vec<i64> = data::champions().iter().filter_map(|c| c["id"].as_i64()).collect();
        owned.insert(
            "CHAMPION".into(),
            champs.iter().copied().filter(|c| c % 4 != 0 && !matches!(c, 266 | 235 | 64 | 238)).collect(),
        );
        owned.insert("CHAMPION_SKIN".into(), data::skins().iter().map(|s| s.0).filter(|s| s % 13 == 0 || *s == 21004).collect());
        owned.insert("SUMMONER_ICON".into(), (501..507).collect());
        owned.insert("WARD_SKIN".into(), [1, 5].into());
        owned.insert("EMOTE".into(), HashSet::new());
        owned.insert("COMPANION".into(), [30001, 30002, 30003, 30004, 30005, 30006].into());
        owned.insert("TFT_MAP_SKIN".into(), [1001, 1002, 1003, 1004].into());
        owned.insert("TFT_DAMAGE_SKIN".into(), [2001, 2002, 2003, 2004].into());
        let reward = |name: &str, header: &str, state: &str, icon: &str| {
            json!({ "rewardName": name, "rewardDescription": "", "rewardGroupId": format!("{name}-{header}"), "thumbIconPath": icon, "splashImagePath": "",
                    "headerType": header, "state": state, "selected": state == "Selected", "cardSize": "", "celebrationType": "" })
        };
        let names = ["海克斯科技宝箱", "750 蓝色精萃", "赛季图标", "随机皮肤碎片", "表情", "钥匙", "橙色精萃 100", "神话精萃 5"];
        let track = (1..=24)
            .map(|n| {
                let state = |premium: bool| match n {
                    1..=9 if !premium => "Selected",
                    10 | 11 if !premium => "Unselected",
                    _ if premium => "Locked",
                    _ => "Unlocked",
                };
                let icon = "/lol-game-data/assets/ASSETS/Loot/chest_generic.png";
                let mut options = vec![reward(names[n % 8], "FREE", state(false), icon)];
                if n % 3 == 0 {
                    options.push(reward(names[(n + 3) % 8], "PREMIUM", state(true), icon));
                }
                json!({ "threshold": n.to_string(), "progressRequired": 1000, "rewardOptions": options, "rewardTags": [], "state": state(false) })
            })
            .collect();
        let mut shelf = Self {
            loot: list.into_iter().map(|l| (l["lootId"].as_str().unwrap_or_default().to_string(), l)).collect(),
            owned,
            rp: 2_480,
            price: 100,
            no_quote: false,
            missions: missions(now),
            grants: vec![json!({
                "info": { "id": "grant-1", "status": "PENDING_SELECTION", "dateCreated": iso(now - DAY), "rewardGroupId": "group-1", "selectedIds": [], "grantElements": [], "viewed": false },
                "rewardGroup": {
                    "id": "group-1", "active": true, "productId": "", "rewardStrategy": "SELECTION", "types": [], "celebrationType": "NONE", "childRewardGroupIds": [], "media": {},
                    "localizations": { "title": "老玩家回馈：三选一", "description": "" }, "selectionStrategyConfig": { "minSelectionsAllowed": 1, "maxSelectionsAllowed": 1 },
                    "rewards": [
                        { "id": "pick-a", "itemId": "103", "itemType": "CHAMPION", "quantity": 1, "localizations": { "title": "阿狸", "details": "" }, "media": { "iconUrl": data::art_path(103_000, "tile") } },
                        { "id": "pick-b", "itemId": "81", "itemType": "CHAMPION", "quantity": 1, "localizations": { "title": "伊泽瑞尔", "details": "" }, "media": { "iconUrl": data::art_path(81_000, "tile") } },
                        { "id": "pick-c", "itemId": "1", "itemType": "CURRENCY", "quantity": 900, "localizations": { "title": "蓝色精萃", "details": "" }, "media": { "iconUrl": "/lol-game-data/assets/ASSETS/Loot/currency_champion.png" } }
                    ]
                }
            })],
            track,
            bonus: vec![],
            catalog: vec![],
            rolls: 0,
            now,
        };
        shelf.catalog = shelf.stock_catalog();
        shelf
    }

    fn stock_catalog(&self) -> Vec<Value> {
        let now = self.now;
        let entry = |kind: &str, sub: &str, id: i64, name: &str, prices: &[(&str, i64)], days: i64, needs: Value| {
            json!({
                "inventoryType": kind, "subInventoryType": sub, "itemId": id, "active": true, "maxQuantity": 1, "offerId": format!("{kind}-{id}"),
                "prices": prices.iter().map(|(c, n)| json!({ "currency": c, "cost": n, "discount": 0.0 })).collect::<Vec<_>>(),
                "itemRequirements": needs, "releaseDate": iso(now - days as f64 * DAY), "tags": [], "sale": null,
                "localizations": { "zh_CN": { "language": "zh_CN", "name": name, "description": null } }
            })
        };
        let mut all = Vec::new();
        for c in data::champions() {
            let id = c["id"].as_i64().unwrap_or(0);
            let (ip, rp) = [(450, 260), (1350, 585), (3150, 790), (4800, 880), (6300, 975)][data::dice(id, 7, 0..5) as usize];
            let name = data::champion_title(id);
            all.push(entry("CHAMPION", "", id, &name, &[("IP", ip), ("RP", rp)], data::dice(id, 8, 30..4000), json!([])));
        }
        let need = |kind: &str, id: i64| json!([{ "inventoryType": kind, "itemId": id }]);
        for (i, (id, name)) in data::skins().into_iter().filter(|s| s.0 % 1000 != 0).enumerate() {
            let rp = [790, 990, 1350, 1350, 1820][data::dice(id, 9, 0..5) as usize];
            let mut e = entry("CHAMPION_SKIN", "", id, &name, &[("RP", rp)], 3_000 - i as i64, need("CHAMPION", id / 1000));
            e["releaseDate"] = json!(iso(now - data::dice(id, 11, 2..3500) as f64 * DAY));
            if data::dice(id, 10, 0..100) < 3 {
                e["sale"] = json!({ "startDate": iso(now - 2.0 * DAY), "endDate": iso(now + 3.0 * DAY), "prices": [{ "currency": "RP", "cost": rp / 2, "discount": 0.5 }] });
            }
            all.push(e);
        }
        for (id, name, base) in data::chromas() {
            all.push(entry(
                "CHAMPION_SKIN",
                "RECOLOR",
                id,
                &name,
                &[("RP", 290)],
                data::dice(id, 11, 2..2000),
                need("CHAMPION_SKIN", base),
            ));
        }
        for id in 501..586 {
            all.push(entry(
                "SUMMONER_ICON",
                "",
                id,
                &format!("头像 {id}"),
                &[("RP", 250), ("IP", 900)],
                (id - 500) * 7,
                json!([]),
            ));
        }
        for w in data::wards() {
            all.push(entry(
                "WARD_SKIN",
                "",
                w["id"].as_i64().unwrap_or(0),
                w["name"].as_str().unwrap_or(""),
                &[("RP", 640)],
                900,
                json!([]),
            ));
        }
        for e in data::emotes() {
            all.push(entry(
                "EMOTE",
                "",
                e["id"].as_i64().unwrap_or(0),
                e["name"].as_str().unwrap_or(""),
                &[("RP", 350)],
                200,
                json!([]),
            ));
        }
        // 真实目录里有大量下架和没有价格的条目
        let mut gone = entry("CHAMPION_SKIN", "", 1002, "下架的皮肤", &[("RP", 1)], 1, json!([]));
        gone["active"] = json!(false);
        all.push(gone);
        all
    }

    /// 涨价开关只影响读取时的数字，和真实商城改价一样。
    fn priced(&self, item: &Value) -> Value {
        let mut item = item.clone();
        for list in [&["prices"][..], &["sale", "prices"][..]] {
            let slot = list.iter().fold(&mut item, |v, k| &mut v[*k]);
            for p in slot.as_array_mut().into_iter().flatten() {
                p["cost"] = json!(p["cost"].as_i64().unwrap_or(0) * self.price / 100);
            }
        }
        item
    }

    fn count(&self, id: &str) -> i64 {
        self.loot.get(id).and_then(|l| l["count"].as_i64()).unwrap_or(0)
    }

    pub fn drain(&mut self, id: &str) {
        self.give(id, -self.count(id));
    }

    fn give(&mut self, id: &str, delta: i64) -> Value {
        let entry = self.loot.entry(id.into()).or_insert_with(|| {
            let number = |p: &str| id.strip_prefix(p).and_then(|n| n.parse::<i64>().ok());
            if let Some(n) = number("CHAMPION_RENTAL_") {
                champion_shard(n, 0, 4800, false)
            } else if let Some(n) = number("CHAMPION_SKIN_RENTAL_") {
                skin_shard(n, 1350, "EPIC", "REDEEMABLE_RENTAL")
            } else {
                loot(id, if id.starts_with("CURRENCY") { "CURRENCY" } else { "MATERIAL" }, "", 0, "")
            }
        });
        let left = entry["count"].as_i64().unwrap_or(0) + delta;
        entry["count"] = json!(left);
        let mut shown = entry.clone();
        if left <= 0 {
            self.loot.remove(id);
        }
        shown["count"] = json!(left.max(0));
        json!({ "deltaCount": delta, "playerLoot": shown })
    }

    fn recipes(&self, id: &str) -> Vec<Value> {
        let Some(l) = self.loot.get(id) else { return vec![] };
        let one = |s: &str| vec![s.to_string()];
        let essence = l["upgradeEssenceName"].as_str().unwrap_or("");
        let kind = l["type"].as_str().unwrap_or("");
        match id {
            "CHEST_generic" | "CHEST_224" => {
                vec![recipe(&format!("{id}_OPEN"), "OPEN", &[(&one(id), 1), (&one("MATERIAL_key"), 1)], &[], "")]
            }
            "CHEST_96" => vec![recipe("CHEST_96_OPEN", "OPEN", &[(&one(id), 1)], &[], "")],
            "MATERIAL_key_fragment" => {
                vec![recipe("MATERIAL_key_fragment_forge", "FORGE", &[(&one(id), 3)], &[("MATERIAL_key", 1)], "海克斯科技钥匙")]
            }
            "CURRENCY_mythic" => vec![
                recipe("CURRENCY_mythic_to_cosmetic", "FORGE", &[(&one(id), 10)], &[("CURRENCY_cosmetic", 350)], "橙色精萃"),
                recipe("CURRENCY_mythic_to_chest", "FORGE", &[(&one(id), 40)], &[("CHEST_224", 1)], "杰作宝箱"),
            ],
            _ if kind.ends_with("_RENTAL") => {
                let same: Vec<String> =
                    self.loot.iter().filter(|(_, x)| x["type"] == l["type"]).map(|(k, _)| k.clone()).collect();
                let short = if kind == "SKIN_RENTAL" { "SKIN" } else { "CHAMPION" };
                let mut list = vec![recipe(
                    &format!("{kind}_disenchant"),
                    "DISENCHANT",
                    &[(&one(id), 1)],
                    &[(essence, l["disenchantValue"].as_i64().unwrap_or(0))],
                    "",
                )];
                if l["redeemableStatus"] != "ALREADY_OWNED" {
                    let cost = l["upgradeEssenceValue"].as_i64().unwrap_or(0);
                    list.push(recipe(&format!("{short}_upgrade"), "UPGRADE", &[(&one(id), 1), (&one(essence), cost)], &[], ""));
                }
                if self.loot.values().filter(|x| x["type"] == l["type"]).filter_map(|x| x["count"].as_i64()).sum::<i64>() >= 3 {
                    list.push(recipe(&format!("{short}_reroll"), "REROLL", &[(&same, 1), (&same, 1), (&same, 1)], &[], ""));
                }
                list
            }
            _ => vec![],
        }
    }

    pub fn read(&self, path: &str, query: &str) -> Option<(u16, Value)> {
        let param = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
        let ok = |v: Value| Some((200, v));
        match path {
            LOOT => ok(json!(self.loot)),
            MISSIONS => ok(json!(self.missions)),
            GRANTS => ok(json!(self.grants)),
            EVENTS => ok(self.events()),
            "/lol-store/v1/catalog" => ok(self.catalog.iter().map(|c| self.priced(c)).collect()),
            "/lol-inventory/v1/wallet" => ok(json!({ "lol_blue_essence": self.count("CURRENCY_champion"), "RP": self.rp })),
            "/lol-inventory/v1/inventory" => {
                let kinds = param("inventoryTypes").unwrap_or("").replace("%5B", "").replace("%5D", "").replace("%22", "");
                let list = kinds.split(',').filter_map(|k| Some((k, self.owned.get(k)?)));
                ok(list
                    .flat_map(|(k, ids)| {
                        ids.iter()
                            .map(move |i| json!({ "itemId": i, "inventoryType": k, "owned": true, "ownershipType": "OWNED" }))
                    })
                    .collect())
            }
            "/lol-purchase-widget/v1/purchasable-item" if !self.no_quote => {
                let (kind, id) = (param("inventoryType")?, param("itemId")?.parse::<i64>().ok()?);
                let item = self.priced(self.find(kind, id)?);
                let sale = item["sale"]["prices"].as_array();
                let options: Vec<Value> = item["prices"].as_array().into_iter().flatten().map(|p| {
                    let now = sale.and_then(|s| s.iter().find(|s| s["currency"] == p["currency"])).unwrap_or(p);
                    json!({ "priceDetails": [{ "itemKey": { "inventoryType": kind, "itemId": id }, "price": {
                        "currencyType": p["currency"], "price": now["cost"], "originalPrice": p["cost"], "purchasable": true } }] })
                }).collect();
                ok(
                    json!({ "item": { "inventoryType": kind, "itemId": id, "owned": self.has(kind, id), "name": item["localizations"]["zh_CN"]["name"] },
                           "purchaseOptions": options, "dependencies": [], "bundledItems": [], "sale": null, "validationErrors": [] }),
                )
            }
            _ => {
                if let Some(id) = path.strip_prefix("/lol-loot/v1/recipes/initial-item/") {
                    return ok(json!(self.recipes(id)));
                }
                match path.strip_prefix(EVENTS)?.strip_prefix(&format!("/{EVENT}/reward-track/"))? {
                    "items" => ok(json!(self.track)),
                    "bonus-items" => ok(json!(self.bonus)),
                    "xp" => ok(
                        json!({ "currentLevel": 11, "currentLevelXP": 640, "totalLevelXP": 1000, "isBonusPhase": false, "iteration": 0 }),
                    ),
                    _ => None,
                }
            }
        }
    }

    fn has(&self, kind: &str, id: i64) -> bool {
        self.owned.get(kind).is_some_and(|s| s.contains(&id))
    }

    fn find(&self, kind: &str, id: i64) -> Option<&Value> {
        self.catalog.iter().find(|c| c["inventoryType"] == kind && c["itemId"] == id && c["active"] == true)
    }

    fn events(&self) -> Value {
        let ready = self
            .track
            .iter()
            .flat_map(|t| t["rewardOptions"].as_array().into_iter().flatten())
            .filter(|o| o["state"] == "Unselected")
            .count();
        json!([{ "eventId": EVENT, "eventInfo": {
            "eventId": EVENT, "eventName": "第三赛季 第二幕", "eventType": "kSeasonPass", "eventIcon": "", "startDate": iso(self.now - 20.0 * DAY),
            "endDate": iso(self.now + 26.0 * DAY), "progressEndDate": iso(self.now + 23.0 * DAY), "isPassPurchased": false,
            "unclaimedRewardCount": ready, "currentTokenBalance": 0, "eventTokenImage": "", "lockedTokenCount": 0
        }}])
    }

    /// 写请求。返回回复和需要推送的地址。
    pub fn write(&mut self, method: &str, path: &str, body: &Value) -> Option<((u16, Value), Vec<&'static str>)> {
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let no = |status: u16, why: &str| {
            Some(((status, json!({ "errorCode": "RPC_ERROR", "httpStatus": status, "message": why })), vec![]))
        };
        match (method, &parts[..]) {
            ("POST", ["lol-loot", "v1", "recipes", name, "craft"]) => {
                let picks: Vec<String> =
                    body.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
                let Some(found) = picks.first().and_then(|p| self.recipes(p).into_iter().find(|r| r["recipeName"] == *name))
                else {
                    return no(500, "RECIPE_NOT_FOUND");
                };
                let slots = found["slots"].as_array().cloned().unwrap_or_default();
                let mut need: BTreeMap<String, i64> = BTreeMap::new();
                for (slot, pick) in slots.iter().zip(&picks) {
                    if slot["lootIds"].as_array().is_none_or(|ids| ids.iter().all(|i| i != pick)) {
                        return no(500, "INVALID_LOOT");
                    }
                    *need.entry(pick.clone()).or_default() += slot["quantity"].as_i64().unwrap_or(1);
                }
                if slots.len() != picks.len() || need.iter().any(|(id, n)| self.count(id) < *n) {
                    return no(500, "NOT_ENOUGH_LOOT");
                }
                let source = self.loot[&picks[0]].clone();
                let removed: Vec<Value> = need.iter().map(|(id, n)| self.give(id, -n)).collect();
                let (mut added, mut redeemed) = (vec![], vec![]);
                for o in found["outputs"].as_array().into_iter().flatten() {
                    added.push(self.give(o["lootName"].as_str().unwrap_or(""), o["quantity"].as_i64().unwrap_or(1)));
                }
                self.rolls += 1;
                match found["type"].as_str() {
                    Some("OPEN") => {
                        let skins = [84009, 67006, 145014, 51005];
                        added.push(self.give(&format!("CHAMPION_SKIN_RENTAL_{}", skins[self.rolls as usize % 4]), 1));
                        added.push(self.give("CURRENCY_cosmetic", 90));
                    }
                    Some("UPGRADE") => {
                        let id = source["storeItemId"].as_i64().unwrap_or(0);
                        let kind = if source["type"] == "SKIN_RENTAL" { "CHAMPION_SKIN" } else { "CHAMPION" };
                        self.owned.entry(kind.into()).or_default().insert(id);
                        let mut got = source.clone();
                        got["lootId"] = source["upgradeLootName"].clone();
                        redeemed.push(json!({ "deltaCount": 1, "playerLoot": got }));
                    }
                    Some("REROLL") => {
                        let mut got = if source["type"] == "SKIN_RENTAL" {
                            skin_shard(134007, 1350, "EPIC", "REDEEMABLE")
                        } else {
                            champion_shard(134, 1, 4800, false)
                        };
                        got["lootId"] = got["upgradeLootName"].clone();
                        redeemed.push(json!({ "deltaCount": 1, "playerLoot": got }));
                    }
                    _ => {}
                }
                Some(((200, json!({ "added": added, "redeemed": redeemed, "removed": removed })), vec![LOOT]))
            }
            ("POST", ["lol-purchase-widget", "v2", "purchaseItems"]) => {
                let item = &body["items"][0];
                let (kind, id) = (
                    item["itemKey"]["inventoryType"].as_str().unwrap_or("").to_string(),
                    item["itemKey"]["itemId"].as_i64().unwrap_or(0),
                );
                let pay = &item["purchaseCurrencyInfo"];
                let currency = pay["currencyType"].as_str().unwrap_or("").to_string();
                let Some(offer) = self.find(&kind, id).map(|c| self.priced(c)) else { return no(500, "purchase.itemNotFound") };
                if self.has(&kind, id) {
                    return no(500, "purchase.alreadyOwned");
                }
                let cost = |list: &Value| {
                    list.as_array()
                        .into_iter()
                        .flatten()
                        .find(|p| p["currency"] == currency.as_str())
                        .and_then(|p| p["cost"].as_i64())
                };
                let price = cost(&offer["sale"]["prices"]).or(cost(&offer["prices"]));
                if price.is_none() || price != pay["price"].as_i64() {
                    return no(500, "purchase.priceMismatch");
                }
                let missing = offer["itemRequirements"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|r| !self.has(r["inventoryType"].as_str().unwrap_or(""), r["itemId"].as_i64().unwrap_or(0)));
                if missing {
                    return no(500, "purchase.summonerMissingRequiredItems");
                }
                let price = price.unwrap_or(0);
                let have = if currency == "IP" { self.count("CURRENCY_champion") } else { self.rp };
                if have < price {
                    return no(500, "purchase.notEnoughCurrency");
                }
                if currency == "IP" {
                    self.give("CURRENCY_champion", -price);
                } else {
                    self.rp -= price;
                }
                self.owned.entry(kind).or_default().insert(id);
                Some((
                    (200, json!({ "transactions": [{ "itemKey": item["itemKey"], "status": "OK" }] })),
                    vec![LOOT, "/lol-inventory/v1/wallet"],
                ))
            }
            ("PUT", ["lol-missions", "v1", "player", id]) => {
                let Some(m) = self.missions.iter_mut().find(|m| m["id"] == *id && m["status"] == "SELECT_REWARDS") else {
                    return no(400, "MISSION_NOT_FOUND");
                };
                m["status"] = json!("COMPLETED");
                Some(((204, Value::Null), vec![MISSIONS]))
            }
            ("POST", ["lol-rewards", "v1", "grants", id, "select"]) => {
                let before = self.grants.len();
                self.grants.retain(|g| g["info"]["id"] != *id);
                if before == self.grants.len() { no(404, "GRANT_NOT_FOUND") } else { Some(((200, Value::Null), vec![GRANTS])) }
            }
            ("POST", ["lol-event-hub", "v1", "events", EVENT, "reward-track", "claim-all"]) => {
                for o in self.track.iter_mut().flat_map(|t| t["rewardOptions"].as_array_mut().into_iter().flatten()) {
                    if o["state"] == "Unselected" {
                        o["state"] = json!("Selected");
                    }
                }
                Some(((204, Value::Null), vec![EVENTS]))
            }
            _ => None,
        }
    }
}

fn missions(now: f64) -> Vec<Value> {
    let m = |id: &str, title: &str, text: &str, status: &str, at: i64, total: i64, days: f64, series: &str, rewards: Value| {
        let choice = rewards.as_array().is_some_and(|r| r.iter().any(|r| r["rewardGroup"] == "2"));
        json!({
            "id": id, "title": title, "description": text, "helperText": "", "status": status, "missionType": "ONETIME", "seriesName": series, "iconImageUrl": "",
            "endTime": (now + days * DAY) as i64, "sequence": 1, "isNew": false, "viewed": true,
            "objectives": [{ "description": text, "status": "", "progress": { "currentProgress": at, "totalCount": total, "lastViewedProgress": 0 } }],
            "rewardStrategy": { "groupStrategy": if choice { "SELECT_FROM_GROUPS" } else { "ALL_GROUPS" }, "selectMaxGroupCount": 1, "selectMinGroupCount": 1 },
            "rewards": rewards
        })
    };
    let r = |group: &str, kind: &str, text: &str, quantity: i64, icon: &str| json!({ "rewardGroup": group, "rewardType": kind, "description": text, "quantity": quantity, "itemId": text, "iconUrl": icon, "smallIconUrl": "" });
    const A: &str = "/lol-game-data/assets/ASSETS/Loot/";
    let (blue, key, chest) =
        (format!("{A}currency_champion.png"), format!("{A}hextechkey_490x490reward.png"), format!("{A}chest_generic.png"));
    vec![
        m(
            "mission-choice",
            "周末挑战：选一份奖励",
            "赢下 3 局任意模式",
            "SELECT_REWARDS",
            3,
            3,
            2.0,
            "weekly",
            json!([
                r("1", "HEXTECH_CRAFTING", "海克斯科技宝箱", 1, &chest),
                r("2", "HEXTECH_CRAFTING", "海克斯科技钥匙", 1, &key)
            ]),
        ),
        m(
            "mission-first",
            "每日首胜",
            "赢下一局召唤师峡谷或嚎哭深渊",
            "PENDING",
            0,
            1,
            0.6,
            "daily",
            json!([r("1", "CURRENCY", "蓝色精萃", 50, &blue), r("1", "PASS_XP", "通行证经验", 200, "")]),
        ),
        m(
            "mission-vision",
            "照亮河道",
            "插下或排掉 60 个守卫",
            "PENDING",
            41,
            60,
            5.0,
            "weekly",
            json!([r("1", "PASS_XP", "通行证经验", 500, "")]),
        ),
        m(
            "mission-assist",
            "并肩作战",
            "和好友组队完成 5 局",
            "PENDING",
            2,
            5,
            5.0,
            "weekly",
            json!([r("1", "CURRENCY", "蓝色精萃", 300, &blue)]),
        ),
        m(
            "mission-epic",
            "峡谷猎手",
            "你的队伍击杀 12 条巨龙<br>或纳什男爵",
            "PENDING",
            7,
            12,
            23.0,
            "season",
            json!([r("1", "HEXTECH_CRAFTING", "海克斯科技宝箱", 1, &chest)]),
        ),
        m(
            "mission-cs",
            "补刀练习生",
            "累计击杀 1500 个小兵",
            "PENDING",
            1_120,
            1_500,
            23.0,
            "season",
            json!([r("1", "PASS_XP", "通行证经验", 800, "")]),
        ),
        m(
            "mission-done",
            "热身局",
            "完成 1 局对局",
            "COMPLETED",
            1,
            1,
            5.0,
            "weekly",
            json!([r("1", "CURRENCY", "蓝色精萃", 50, &blue)]),
        ),
        m("mission-internal", "DO NOT TRANSLATE test", "x", "PENDING", 0, 1, 5.0, "", json!([])),
    ]
}
