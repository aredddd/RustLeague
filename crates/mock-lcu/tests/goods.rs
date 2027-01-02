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

fn asked(rig: &Rig) -> usize {
    rig.effects.iter().filter(|e| matches!(e, flow::Effect::Fetch { uri, .. } if uri == "/lol-store/v1/catalog")).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn store_is_ready_before_it_is_opened() {
    let mut rig = Rig::new("warm", fast(1.0)).await;
    rig.until("没点商城也读好了", |m| !m.goods.catalog.is_empty()).await;
    assert_eq!(asked(&rig), 1);
    rig.act(Intent::Load(Section::Store));
    assert_eq!(*rig.model.goods.load(Section::Store), Load::Ready, "点进去不该再看到读取中");
    assert_eq!(asked(&rig), 1, "目录只读一次");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_the_store_while_it_is_warming_does_not_ask_twice() {
    let mut rig = Rig::new("warm-twice", fast(1.0)).await;
    rig.until("开始读了", |m| *m.goods.load(Section::Store) == Load::Loading).await;
    rig.act(Intent::Load(Section::Store));
    rig.until("读好", |m| !m.goods.catalog.is_empty()).await;
    assert_eq!(asked(&rig), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn store_waits_until_champ_select_is_over() {
    let mut rig = Rig::new("warm-busy", fast(1.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("pick", true);
    rig.until("进选人", |m| m.board.is_some()).await;
    rig.idle(5_000).await;
    assert_eq!(asked(&rig), 0, "选人时不抢资源");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_warming_stays_quiet() {
    let mut rig = Rig::new("warm-fail", mock_lcu::Script { broken: "catalog", ..fast(1.0) }).await;
    rig.until("读失败", |m| matches!(m.goods.load(Section::Store), Load::Failed(_))).await;
    assert!(rig.model.toasts.is_empty(), "没点商城就不该弹提示");
    rig.act(Intent::Load(Section::Store));
    assert_eq!(asked(&rig), 2, "点进去会重新读");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn batch_and_auto_claim_only_takes_unambiguous_rewards_and_preserves_choices() {
    let mut rig = open("auto-claim", Section::Missions).await;
    rig.until("活动就绪", |m| m.goods.grants.len() == 1 && m.goods.events.len() == 1).await;
    let event = rig.model.goods.events[0].event_id.clone();
    rig.act(Intent::LoadTrack(event.clone()));
    let e = event.clone();
    rig.until("通行证未领 2 项", move |m| m.track_ready(&e).len() == 2).await;

    // 开启自动领取：只领通行证等无歧义奖励，绝不动二选一任务与三选一待选奖励
    rig.act(Intent::SetAutoClaimRewards(true));
    let e2 = event.clone();
    rig.until("通行证奖励自动领完", move |m| m.track_ready(&e2).is_empty()).await;
    assert_eq!(rig.sent("/claim-all"), 1);
    assert_eq!(rig.sent("/lol-missions/v1/player/"), 0, "多选一任务不得自动领取");
    assert_eq!(rig.sent("/select"), 0, "多选一待选奖励不得自动领取");
    assert_eq!(rig.model.goods.grants.len(), 1, "多选一待选奖励仍保留给用户手选");
}
