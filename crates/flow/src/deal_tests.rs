//! 每一类操作都过一遍：正常、重复点击、超时后核对、价格或库存变化、余额不足。

use std::collections::HashMap;

use lcu::{
    EngineEvent, HttpError,
    ws::{EventKind, WsEvent},
};
use serde_json::{Value, json};

use super::*;
use crate::model::Intent;

const OPEN: &str = "/lol-loot/v1/recipes/initial-item/CHEST_generic";
const SHARD: &str = "/lol-loot/v1/recipes/initial-item/CHAMPION_RENTAL_86";
const REROLL: &str = "/lol-loot/v1/recipes/initial-item/S1";

/// 假后台：读请求从表里答，写请求只记下来，由测试决定怎么回。
struct Rig {
    m: Model,
    now: Millis,
    table: HashMap<String, Value>,
    sent: Vec<(u64, String, Option<Value>)>,
}

fn item(id: &str, kind: &str, count: i64) -> Value {
    json!({ "lootId": id, "type": kind, "count": count, "itemDesc": id, "redeemableStatus": "REDEEMABLE_RENTAL",
            "upgradeLootName": "CHAMPION_86", "tilePath": "/lol-game-data/x.jpg" })
}

fn slot(n: i64, ids: &[&str], quantity: i64) -> Value {
    json!({ "slotNumber": n, "lootIds": ids, "quantity": quantity })
}

fn catalog(rp: i64) -> Value {
    json!([
        { "inventoryType": "CHAMPION_SKIN", "itemId": 86001, "name": "战神", "prices": [{ "currency": "RP", "cost": rp }],
          "itemRequirements": [{ "inventoryType": "CHAMPION", "itemId": 86 }] },
        { "inventoryType": "CHAMPION", "itemId": 86, "name": "盖伦", "prices": [{ "currency": "IP", "cost": 450 }, { "currency": "RP", "cost": 260 }] }
    ])
}

fn quoted(price: i64) -> Value {
    json!({ "item": { "itemId": 86001, "inventoryType": "CHAMPION_SKIN", "owned": false },
            "purchaseOptions": [{ "priceDetails": [{ "price": { "currencyType": "RP", "price": price, "originalPrice": 4500, "purchasable": true } }] }],
            "validationErrors": [] })
}

const SKIN_QUOTE: &str = "/lol-purchase-widget/v1/purchasable-item?inventoryType=CHAMPION_SKIN&itemId=86001";

impl Rig {
    fn new() -> Self {
        let table = [
            (
                uri::LOOT.to_string(),
                json!({
                    "CHEST_generic": item("CHEST_generic", "CHEST", 2), "MATERIAL_key": item("MATERIAL_key", "MATERIAL", 1),
                    "CHAMPION_RENTAL_86": item("CHAMPION_RENTAL_86", "CHAMPION_RENTAL", 1),
                    "CURRENCY_champion": item("CURRENCY_champion", "CURRENCY", 2000),
                    "S1": item("S1", "SKIN_RENTAL", 1), "S2": item("S2", "SKIN_RENTAL", 1), "S3": item("S3", "SKIN_RENTAL", 1),
                }),
            ),
            (
                OPEN.into(),
                json!([{ "recipeName": "CHEST_generic_OPEN", "type": "OPEN", "outputs": [],
                         "slots": [slot(1, &["MATERIAL_key"], 1), slot(0, &["CHEST_generic"], 1)] }]),
            ),
            (
                SHARD.into(),
                json!([
                    { "recipeName": "CHAMPION_RENTAL_disenchant", "type": "DISENCHANT", "outputs": [{ "lootName": "CURRENCY_champion", "quantity": 90 }],
                      "slots": [slot(0, &["CHAMPION_RENTAL_86"], 1)] },
                    { "recipeName": "CHAMPION_upgrade", "type": "UPGRADE", "outputs": [],
                      "slots": [slot(0, &["CHAMPION_RENTAL_86"], 1), slot(1, &["CURRENCY_champion"], 270)] }
                ]),
            ),
            (
                REROLL.into(),
                json!([{ "recipeName": "SKIN_reroll", "type": "REROLL", "outputs": [],
                         "slots": [slot(0, &["S1", "S2", "S3"], 1), slot(1, &["S1", "S2", "S3"], 1), slot(2, &["S1", "S2", "S3"], 1)] }]),
            ),
            (uri::WALLET.into(), json!({ "lol_blue_essence": 12_000, "RP": 5_000 })),
            (uri::CATALOG.into(), catalog(4_500)),
            (uri::owned("CHAMPION_SKIN"), json!([{ "itemId": 1, "owned": true }])),
            (uri::owned("CHAMPION"), json!([{ "itemId": 86, "owned": true }])),
            (SKIN_QUOTE.into(), quoted(4_500)),
            (
                uri::MISSIONS.into(),
                json!([{ "id": "m1", "title": "首胜", "status": "SELECT_REWARDS",
                         "rewardStrategy": { "groupStrategy": "SELECT_FROM_GROUPS", "selectMaxGroupCount": 1 },
                         "rewards": [{ "rewardGroup": "a", "description": "50 蓝色精萃", "quantity": 50, "itemId": "1", "rewardType": "CURRENCY" },
                                     { "rewardGroup": "b", "description": "钥匙碎片", "quantity": 1, "itemId": "2", "rewardType": "HEXTECH" }] }]),
            ),
            (
                uri::GRANTS.into(),
                json!([{ "info": { "id": "g1", "status": "PENDING_SELECTION" },
                         "rewardGroup": { "id": "rg", "localizations": { "title": "升级奖励" }, "selectionStrategyConfig": { "maxSelectionsAllowed": 1, "minSelectionsAllowed": 1 },
                                          "rewards": [{ "id": "r1", "quantity": 1, "localizations": { "title": "英雄碎片" } }, { "id": "r2", "quantity": 1, "localizations": { "title": "宝箱" } }] } }]),
            ),
            (
                uri::EVENTS.into(),
                json!([{ "eventId": "e1", "eventInfo": { "eventName": "第三赛季", "unclaimedRewardCount": 1 } }]),
            ),
            (
                uri::track("e1", "items"),
                json!([{ "threshold": "1", "rewardOptions": [{ "rewardName": "宝箱", "rewardGroupId": "x", "state": "Unselected" }] },
                       { "threshold": "2", "rewardOptions": [{ "rewardName": "钥匙", "rewardGroupId": "y", "state": "Unlocked" }] }]),
            ),
            (uri::track("e1", "bonus-items"), json!([])),
        ];
        let mut rig = Self { m: Model::default(), now: 1_000, table: table.into_iter().collect(), sent: vec![] };
        rig.m.connected = true;
        rig.m.me = Some(Summoner { summoner_id: 7, ..Default::default() });
        for s in [goods::Section::Loot, goods::Section::Missions, goods::Section::Store] {
            rig.act(Intent::Load(s));
        }
        for u in [OPEN, SHARD, REROLL] {
            let fx = vec![Effect::Fetch { uri: u.into(), rev: 0 }];
            rig.answer(fx);
        }
        rig.act(Intent::LoadTrack("e1".into()));
        rig
    }

    fn answer(&mut self, mut fx: Vec<Effect>) {
        while let Some(effect) = (!fx.is_empty()).then(|| fx.remove(0)) {
            match effect {
                Effect::Fetch { uri, rev } => {
                    let missing = HttpError::Status { status: 404, message: "RESOURCE_NOT_FOUND".into() };
                    let result = self.table.get(&uri).cloned().ok_or(missing);
                    fx.extend(self.m.on_event(EngineEvent::Fetched { uri, rev, result }, self.now, 0.0));
                }
                Effect::Send { op, path, body, .. } => self.sent.push((op, path, body)),
                _ => {}
            }
        }
    }

    fn act(&mut self, intent: Intent) {
        let fx = self.m.act(intent, self.now);
        self.answer(fx);
    }

    /// 打开确认单，等够时间。
    fn prepare(&mut self, kind: DealKind) {
        self.act(Intent::Prepare(kind));
        self.now += ARM_MS;
    }

    fn confirm(&mut self) {
        self.act(Intent::Commit);
    }

    fn reply(&mut self, result: Result<Value, HttpError>) {
        let op = self.sent.last().expect("应当已发送").0;
        let fx = self.m.on_event(EngineEvent::Sent { op, result }, self.now, 0.0);
        self.answer(fx);
    }

    fn wait(&mut self, ms: Millis) {
        for _ in 0..ms / 500 {
            self.now += 500;
            let fx = self.m.tick(self.now);
            self.answer(fx);
        }
    }

    fn push(&mut self, uri: &str) {
        let data = self.table[uri].clone();
        let event = EngineEvent::Pushed(WsEvent { uri: uri.into(), kind: EventKind::Update, data });
        let fx = self.m.on_event(event, self.now, 0.0);
        self.answer(fx);
    }

    fn step(&self) -> &Step {
        &self.m.deal.as_ref().expect("有一笔进行中").step
    }

    fn quote(&self) -> &Quote {
        self.m.deal.as_ref().and_then(|d| d.quote.as_ref()).expect("有确认单")
    }

    fn failed(&self, part: &str) {
        assert!(matches!(self.step(), Step::Failed(why) if why.contains(part)), "应当因“{part}”中止，实际 {:?}", self.step());
        assert!(self.sent.is_empty(), "不该发出任何请求");
    }

    /// 让假后台变成“这笔已经生效”的样子。
    fn apply(&mut self, kind: &DealKind) {
        match kind {
            DealKind::Craft { picks, .. } => {
                for p in picks {
                    let loot = self.table.get_mut(uri::LOOT).unwrap();
                    let left = loot[p]["count"].as_i64().unwrap() - 1;
                    loot[p]["count"] = json!(left);
                }
            }
            DealKind::Buy { kind, id, .. } => {
                self.table.insert(uri::owned(kind), json!([{ "itemId": id, "owned": true }]));
            }
            DealKind::Mission { .. } => self.table.get_mut(uri::MISSIONS).unwrap()[0]["status"] = json!("COMPLETED"),
            DealKind::Grant { .. } => {
                self.table.insert(uri::GRANTS.into(), json!([]));
            }
            DealKind::Track { .. } => {
                self.table.get_mut(&uri::track("e1", "items")).unwrap()[0]["rewardOptions"][0]["state"] = json!("Selected")
            }
        }
    }
}

fn craft(recipe: &str, picks: &[&str]) -> DealKind {
    DealKind::Craft { recipe: recipe.into(), picks: picks.iter().map(|p| p.to_string()).collect() }
}

fn skin() -> DealKind {
    DealKind::Buy { kind: "CHAMPION_SKIN".into(), id: 86001, currency: "RP".into() }
}

/// 七类操作各一个代表，和成功时后台的回复。
fn all() -> Vec<(DealKind, Value)> {
    let loot = json!({ "added": [{ "deltaCount": 1, "playerLoot": { "lootId": "CHAMPION_86", "itemDesc": "盖伦" } }], "redeemed": [], "removed": [] });
    vec![
        (craft("CHEST_generic_OPEN", &["CHEST_generic", "MATERIAL_key"]), loot.clone()),
        (craft("CHAMPION_RENTAL_disenchant", &["CHAMPION_RENTAL_86"]), loot.clone()),
        (craft("CHAMPION_upgrade", &["CHAMPION_RENTAL_86", "CURRENCY_champion"]), loot.clone()),
        (craft("SKIN_reroll", &["S1", "S2", "S3"]), loot),
        (skin(), json!({ "transactions": [{ "status": "ok" }] })),
        (DealKind::Mission { id: "m1".into(), groups: vec!["a".into()] }, Value::Null),
        (DealKind::Grant { id: "g1".into(), picks: vec!["r2".into()] }, Value::Null),
        (DealKind::Track { event: "e1".into() }, Value::Null),
    ]
}

#[test]
fn every_kind_sends_once_however_often_clicked() {
    for (kind, reply) in all() {
        let mut rig = Rig::new();
        rig.act(Intent::Prepare(kind.clone()));
        rig.act(Intent::Prepare(kind.clone()));
        rig.confirm();
        assert!(rig.sent.is_empty(), "{kind:?}：双击的第二下不能落在确认上");
        rig.now += ARM_MS;
        rig.confirm();
        rig.confirm();
        rig.act(Intent::Prepare(kind.clone()));
        rig.confirm();
        assert_eq!(rig.sent.len(), 1, "{kind:?}");
        rig.act(Intent::CloseDeal);
        assert!(rig.m.deal.is_some(), "{kind:?}：发出去以后不能关掉不管");
        rig.reply(Ok(reply));
        assert!(matches!(rig.step(), Step::Done(gain) if !gain.is_empty()), "{kind:?} {:?}", rig.step());
        rig.confirm();
        rig.wait(20_000);
        assert_eq!(rig.sent.len(), 1, "{kind:?}");
    }
}

#[test]
fn every_kind_checks_instead_of_resending_after_timeout() {
    for (kind, _) in all() {
        for error in [HttpError::Unknown, HttpError::BadBody, HttpError::Status { status: 500, message: "RPC_ERROR".into() }] {
            // 其实生效了
            let mut rig = Rig::new();
            rig.prepare(kind.clone());
            rig.confirm();
            rig.reply(Err(error.clone()));
            assert!(matches!(rig.step(), Step::Checking { .. }), "{kind:?} {:?}", rig.step());
            rig.apply(&kind);
            rig.wait(3_000);
            assert!(matches!(rig.step(), Step::Done(_)), "{kind:?} {:?}", rig.step());
            assert_eq!(rig.sent.len(), 1);

            // 确实没生效
            let mut rig = Rig::new();
            rig.prepare(kind.clone());
            rig.confirm();
            rig.reply(Err(error));
            rig.wait(30_000);
            assert!(matches!(rig.step(), Step::Unsure(_)), "{kind:?} {:?}", rig.step());
            assert_eq!(rig.sent.len(), 1, "{kind:?}：绝不自动重发");
            assert_eq!(rig.m.next_wake(rig.now), None, "核对完就该停下");
        }
    }
}

#[test]
fn every_kind_stops_when_things_change_before_sending() {
    for (kind, _) in all() {
        // 点确认的那一刻，后台已经变了
        let mut rig = Rig::new();
        rig.prepare(kind.clone());
        rig.apply(&kind);
        rig.confirm();
        assert!(matches!(rig.step(), Step::Failed(_)), "{kind:?} {:?}", rig.step());
        assert!(rig.sent.is_empty(), "{kind:?}");
    }
}

#[test]
fn every_kind_stops_when_state_is_unreadable() {
    for (kind, _) in all() {
        let mut rig = Rig::new();
        rig.prepare(kind.clone());
        rig.table.clear();
        rig.confirm();
        rig.failed("没有执行");
    }
}

#[test]
fn every_kind_survives_a_disconnect() {
    for (kind, _) in all() {
        let mut rig = Rig::new();
        rig.prepare(kind.clone());
        rig.m.on_event(EngineEvent::Disconnected, rig.now, 0.0);
        rig.failed("断开");

        let mut rig = Rig::new();
        rig.prepare(kind.clone());
        rig.confirm();
        rig.m.on_event(EngineEvent::Disconnected, rig.now, 0.0);
        rig.wait(2_000);
        rig.apply(&kind);
        rig.table.insert(crate::model::uri::ME.into(), json!({ "summonerId": 7 }));
        let fx = rig.m.on_event(EngineEvent::Connected { client_pid: 1 }, rig.now, 0.0);
        rig.answer(fx);
        rig.wait(3_000);
        assert!(matches!(rig.step(), Step::Done(_)), "{kind:?} {:?}", rig.step());
        assert_eq!(rig.sent.len(), 1);
    }
}

#[test]
fn another_account_is_never_used_as_evidence() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.confirm();
    rig.m.on_event(EngineEvent::Disconnected, rig.now, 0.0);
    rig.apply(&skin());
    rig.table.insert(crate::model::uri::ME.into(), json!({ "summonerId": 8 }));
    let fx = rig.m.on_event(EngineEvent::Connected { client_pid: 1 }, rig.now, 0.0);
    rig.answer(fx);
    rig.wait(3_000);
    assert!(matches!(rig.step(), Step::Unsure(why) if why.contains("换了账号")));
}

#[test]
fn quote_says_what_is_spent_gained_and_left() {
    let mut rig = Rig::new();
    rig.prepare(craft("CHAMPION_upgrade", &["CHAMPION_RENTAL_86", "CURRENCY_champion"]));
    let q = rig.quote();
    assert_eq!(q.verb, "合成");
    assert_eq!(
        q.spend.iter().map(|l| (l.id.as_str(), l.amount)).collect::<Vec<_>>(),
        [("CHAMPION_RENTAL_86", 1), ("CURRENCY_champion", 270)]
    );
    assert_eq!(q.gain[0].id, "CHAMPION_86");
    assert!(q.balances.iter().any(|b| b.id == "CURRENCY_champion" && b.before == 2000 && b.after == 1730));

    let mut rig = Rig::new();
    rig.prepare(craft("CHAMPION_RENTAL_disenchant", &["CHAMPION_RENTAL_86"]));
    let q = rig.quote();
    assert!(q.balances.iter().any(|b| b.id == "CURRENCY_champion" && b.after == 2090));
    assert!(q.warning.is_some(), "没有永久拥有时要提醒");

    let mut rig = Rig::new();
    rig.prepare(craft("CHEST_generic_OPEN", &["CHEST_generic", "MATERIAL_key"]));
    assert!(rig.quote().random.is_some());
    assert_eq!(rig.quote().spend.len(), 2);
}

#[test]
fn craft_body_follows_slot_order() {
    let mut rig = Rig::new();
    rig.prepare(craft("CHEST_generic_OPEN", &["CHEST_generic", "MATERIAL_key"]));
    rig.confirm();
    let (_, path, body) = &rig.sent[0];
    assert_eq!(path, "/lol-loot/v1/recipes/CHEST_generic_OPEN/craft?repeat=1");
    assert_eq!(*body, Some(json!(["CHEST_generic", "MATERIAL_key"])));
}

#[test]
fn craft_stops_when_materials_run_short() {
    let mut rig = Rig::new();
    rig.table.get_mut(uri::LOOT).unwrap()["CURRENCY_champion"]["count"] = json!(269);
    rig.prepare(craft("CHAMPION_upgrade", &["CHAMPION_RENTAL_86", "CURRENCY_champion"]));
    rig.failed("不够");
    // 同一件碎片选两次，但只有一件
    let mut rig = Rig::new();
    rig.prepare(craft("SKIN_reroll", &["S1", "S1", "S2"]));
    rig.failed("不够");
}

#[test]
fn craft_stops_when_the_cost_changes_while_confirming() {
    let mut rig = Rig::new();
    rig.prepare(craft("CHAMPION_upgrade", &["CHAMPION_RENTAL_86", "CURRENCY_champion"]));
    rig.table.get_mut(SHARD).unwrap()[1]["slots"][1]["quantity"] = json!(300);
    rig.confirm();
    rig.failed("变了");
}

#[test]
fn open_dialog_closes_itself_when_a_push_changes_the_numbers() {
    let mut rig = Rig::new();
    rig.prepare(craft("CHAMPION_upgrade", &["CHAMPION_RENTAL_86", "CURRENCY_champion"]));
    rig.push(uri::LOOT);
    assert!(matches!(rig.step(), Step::Confirm { .. }), "内容没变就不打扰");
    rig.table.get_mut(uri::LOOT).unwrap()["CURRENCY_champion"]["count"] = json!(1_500);
    rig.push(uri::LOOT);
    rig.failed("变了");
}

#[test]
fn purchase_checks_price_balance_and_ownership() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    assert_eq!((rig.quote().balances[0].before, rig.quote().balances[0].after), (5_000, 500));
    rig.table.insert(SKIN_QUOTE.into(), quoted(4_600));
    rig.confirm();
    rig.failed("变了");

    let mut rig = Rig::new();
    rig.table.insert(uri::WALLET.into(), json!({ "lol_blue_essence": 1, "RP": 4_499 }));
    rig.prepare(skin());
    rig.failed("点券不够");

    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.table.insert(uri::WALLET.into(), json!({ "RP": 100 }));
    rig.confirm();
    rig.failed("不够");

    // 读到的钱包里没有这种货币：不能当作 0，也不能当作够
    let mut rig = Rig::new();
    rig.table.insert(uri::WALLET.into(), json!({}));
    rig.prepare(skin());
    rig.failed("读不到余额");

    let mut rig = Rig::new();
    rig.apply(&skin());
    rig.prepare(skin());
    rig.failed("已经拥有");
}

#[test]
fn purchase_sends_the_confirmed_price() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.confirm();
    let body = rig.sent[0].2.clone().unwrap();
    assert_eq!(body["items"][0]["purchaseCurrencyInfo"], json!({ "currencyType": "RP", "price": 4_500, "purchasable": true }));
    assert_eq!(body["items"][0]["quantity"], 1);
}

#[test]
fn purchase_falls_back_to_the_catalog_when_single_quote_is_missing() {
    let mut rig = Rig::new();
    rig.table.remove(SKIN_QUOTE);
    rig.prepare(skin());
    assert!(matches!(rig.step(), Step::Confirm { .. }), "{:?}", rig.step());
    rig.table.insert(uri::CATALOG.into(), catalog(4_800));
    rig.confirm();
    rig.failed("变了");

    let mut rig = Rig::new();
    rig.table.remove(SKIN_QUOTE);
    rig.prepare(skin());
    rig.confirm();
    assert_eq!(rig.sent.len(), 1);
}

#[test]
fn purchase_without_a_receipt_is_checked() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.confirm();
    rig.reply(Ok(json!({})));
    assert!(matches!(rig.step(), Step::Checking { .. }));
}

#[test]
fn a_plain_refusal_is_final() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.confirm();
    rig.reply(Err(HttpError::Status { status: 400, message: "purchase.notEnoughCurrency".into() }));
    assert!(matches!(rig.step(), Step::Failed(why) if why.contains("余额不足")));
}

#[test]
fn claims_reject_bad_choices() {
    let mut rig = Rig::new();
    rig.prepare(DealKind::Mission { id: "m1".into(), groups: vec!["a".into(), "b".into()] });
    rig.failed("没有选好");
    let mut rig = Rig::new();
    rig.prepare(DealKind::Grant { id: "g1".into(), picks: vec![] });
    rig.failed("没有选好");
}

#[test]
fn champ_select_cancels_an_unconfirmed_deal() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    let event = EngineEvent::Pushed(WsEvent {
        uri: crate::model::uri::PHASE.into(),
        kind: EventKind::Update,
        data: json!("ChampSelect"),
    });
    rig.m.on_event(event, rig.now, 0.0);
    assert!(rig.m.deal.is_none());
}

#[test]
fn closing_a_failed_purchase_refreshes_prices() {
    let mut rig = Rig::new();
    rig.prepare(skin());
    rig.table.insert(SKIN_QUOTE.into(), quoted(4_800));
    rig.table.insert(uri::CATALOG.into(), catalog(4_800));
    rig.confirm();
    rig.failed("变了");
    rig.act(Intent::CloseDeal);
    assert_eq!(rig.m.goods.offer("CHAMPION_SKIN", 86001).unwrap().prices[0].cost, 4_800);
}
