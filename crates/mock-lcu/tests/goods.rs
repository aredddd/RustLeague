//! 端到端：战利品、领取、购买。重点是断网、改价、连点时到底发了几次。

mod common;

use std::time::Duration;

use common::{Rig, fast};
use flow::{DealKind, Intent, Model, Section, Step, goods::Load};
use mock_lcu::FaultKind;

fn loot(recipe: &str, picks: &[&str]) -> DealKind {
    DealKind::Craft { recipe: recipe.into(), picks: picks.iter().map(|p| p.to_string()).collect() }
}

fn skin(id: i64) -> DealKind {
    DealKind::Buy { kind: "CHAMPION_SKIN".into(), id, currency: "RP".into() }
}

fn step(m: &Model) -> Option<&Step> {
    m.deal.as_ref().map(|d| &d.step)
}

fn done(m: &Model) -> bool {
    matches!(step(m), Some(Step::Done(_)))
}

async fn open(name: &str, section: Section) -> Rig {
    let mut rig = Rig::new(name, fast(5.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.champions.is_empty()).await;
    rig.act(Intent::Load(section));
    rig.until("内容读好", move |m| *m.goods.load(section) == Load::Ready).await;
    rig
}

async fn ask(rig: &mut Rig, kind: DealKind) {
    rig.act(Intent::Prepare(kind));
    rig.until("确认单", |m| matches!(step(m), Some(Step::Confirm { .. }))).await;
    tokio::time::sleep(Duration::from_millis(flow::deal::ARM_MS + 20)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chest_opens_once_and_shows_what_came_out() {
    let mut rig = open("chest", Section::Loot).await;
    let kind = loot("CHEST_generic_OPEN", &["CHEST_generic", "MATERIAL_key"]);
    ask(&mut rig, kind).await;
    rig.act(Intent::Commit);
    rig.act(Intent::Commit);
    rig.until("打开了", done).await;
    assert!(matches!(step(&rig.model), Some(Step::Done(got)) if got.len() == 2));
    rig.until("库存更新", |m| m.goods.stock("CHEST_generic") == 2 && m.goods.stock("MATERIAL_key") == 1).await;
    assert_eq!(rig.sent("/craft"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn craft_with_lost_reply_is_verified_not_resent() {
    let mut rig = open("craft-lost", Section::Loot).await;
    ask(&mut rig, loot("CHAMPION_upgrade", &["CHAMPION_RENTAL_266", "CURRENCY_champion"])).await;
    rig.mock.fault("/craft", FaultKind::LostReply);
    rig.act(Intent::Commit);
    rig.until("核对出已生效", done).await;
    assert_eq!(rig.model.goods.stock("CHAMPION_RENTAL_266"), 0);
    assert_eq!(rig.sent("/craft"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disenchant_that_never_arrived_is_reported_not_resent() {
    let mut rig = open("craft-never", Section::Loot).await;
    ask(&mut rig, loot("CHAMPION_RENTAL_disenchant", &["CHAMPION_RENTAL_64"])).await;
    rig.mock.fault("/craft", FaultKind::LostRequest);
    rig.act(Intent::Commit);
    rig.until("说清楚没生效", |m| matches!(step(m), Some(Step::Unsure(_)))).await;
    assert_eq!(rig.sent("/craft"), 1);
    assert_eq!(rig.model.goods.stock("CHAMPION_RENTAL_64"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reroll_and_forge_work() {
    let mut rig = open("reroll", Section::Loot).await;
    let picks = ["CHAMPION_SKIN_RENTAL_21004", "CHAMPION_SKIN_RENTAL_92004", "CHAMPION_SKIN_RENTAL_412002"];
    ask(&mut rig, loot("SKIN_reroll", &picks)).await;
    rig.act(Intent::Commit);
    rig.until("重铸完成", done).await;
    rig.act(Intent::CloseDeal);
    ask(&mut rig, loot("MATERIAL_key_fragment_forge", &["MATERIAL_key_fragment"])).await;
    rig.act(Intent::Commit);
    rig.until("合成钥匙", |m| m.goods.stock("MATERIAL_key") == 3 && m.goods.stock("MATERIAL_key_fragment") == 4).await;
    assert_eq!(rig.sent("/craft"), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purchase_pays_once_even_if_the_reply_is_lost() {
    let mut rig = open("buy", Section::Store).await;
    rig.until("钱包", |m| m.goods.balance("RP") == Some(2_480)).await;
    let id = sellable(&rig.model);
    ask(&mut rig, skin(id)).await;
    let cost = rig.model.deal.as_ref().unwrap().quote.as_ref().unwrap().spend[0].amount;
    rig.mock.fault("purchaseItems", FaultKind::LostReply);
    rig.act(Intent::Commit);
    rig.act(Intent::Commit);
    rig.until("核对出已买到", done).await;
    rig.until("余额更新", move |m| m.goods.balance("RP") == Some(2_480 - cost) && m.goods.has("CHAMPION_SKIN", id)).await;
    assert_eq!(rig.sent("purchaseItems"), 1);
    rig.act(Intent::CloseDeal);
    rig.act(Intent::Prepare(skin(id)));
    rig.until("不能重复买", |m| matches!(step(m), Some(Step::Failed(why)) if why.contains("已经拥有"))).await;
    assert_eq!(rig.sent("purchaseItems"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purchase_stops_when_price_or_balance_changes() {
    let mut rig = open("buy-change", Section::Store).await;
    let id = sellable(&rig.model);
    ask(&mut rig, skin(id)).await;
    rig.mock.tweak("price");
    rig.act(Intent::Commit);
    rig.until("涨价后中止", |m| matches!(step(m), Some(Step::Failed(why)) if why.contains("变了"))).await;
    rig.act(Intent::CloseDeal);
    // 没有单件报价接口时改用整份目录核价，同样有效
    rig.mock.tweak("no-quote");
    ask(&mut rig, skin(id)).await;
    rig.mock.tweak("poor");
    rig.until("没钱时确认单自动作废", |m| matches!(step(m), Some(Step::Failed(_)))).await;
    rig.act(Intent::CloseDeal);
    rig.act(Intent::Prepare(skin(id)));
    rig.until("余额不足", |m| matches!(step(m), Some(Step::Failed(why)) if why.contains("点券不够"))).await;
    assert_eq!(rig.sent("purchaseItems"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rewards_are_claimed_once_each() {
    let mut rig = open("claim", Section::Missions).await;
    rig.until("奖励和活动", |m| m.goods.grants.len() == 1 && m.goods.events.len() == 1).await;
    let event = rig.model.goods.events[0].event_id.clone();
    rig.act(Intent::LoadTrack(event.clone()));
    let e = event.clone();
    rig.until("通行证", move |m| m.track_ready(&e).len() == 2).await;
    let jobs = [
        (DealKind::Mission { id: "mission-choice".into(), groups: vec!["1".into()] }, "/lol-missions/v1/player/"),
        (DealKind::Grant { id: "grant-1".into(), picks: vec!["pick-c".into()] }, "/select"),
        (DealKind::Track { event }, "/claim-all"),
    ];
    for (kind, path) in jobs {
        ask(&mut rig, kind).await;
        rig.mock.fault(path, FaultKind::LostReply);
        rig.act(Intent::Commit);
        rig.act(Intent::Commit);
        rig.until("领到了", done).await;
        assert_eq!(rig.sent(path), 1, "{path}");
        rig.act(Intent::CloseDeal);
    }
    rig.until("没有可领的了", |m| m.goods.claimable() == 0).await;
}

/// 已经有英雄、还没有皮肤、点券够买的一款。
fn sellable(m: &Model) -> i64 {
    let g = &m.goods;
    let item = g.catalog.iter().find(|c| {
        c.inventory_type == "CHAMPION_SKIN"
            && c.sub_inventory_type.is_empty()
            && !g.has("CHAMPION_SKIN", c.item_id)
            && g.has("CHAMPION", c.item_id / 1000)
            && c.prices[0].cost < 1_500
    });
    item.expect("目录里总有能买的").item_id
}
