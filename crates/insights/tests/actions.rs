//! 三个写操作都经过状态机，跑在模拟后台上，数后台实际收到几次。

#[path = "../../mock-lcu/tests/common/mod.rs"]
mod common;

use common::{Rig, fast};
use flow::{Intent, Phase};
use insights::{Auto, AutoSettings};

/// 像界面那样：每处理一批消息就问一次。
async fn drive(rig: &mut Rig, auto: &mut Auto, ms: u64, done: impl Fn(&Rig) -> bool) {
    let end = rig.now() + ms;
    while rig.now() < end && !done(rig) {
        rig.idle(20).await;
        if let Some(intent) = auto.poll(&rig.model, rig.now()) {
            rig.act(intent);
        }
    }
}

fn auto(delay: u64) -> Auto {
    Auto::new(AutoSettings { accept: true, accept_delay: delay, again: true, again_delay: 200 })
}

#[tokio::test]
async fn accepts_exactly_once_and_plays_again_once() {
    let mut rig = Rig::new("auto-accept", fast(4.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("ready", false);
    let mut auto = auto(300);
    drive(&mut rig, &mut auto, 10_000, |r| r.model.phase == Phase::ChampSelect).await;
    assert_eq!(rig.model.phase, Phase::ChampSelect);
    assert_eq!((rig.sent("ready-check/accept"), rig.sent("ready-check/decline")), (1, 0));

    rig.mock.jump("eog", false);
    drive(&mut rig, &mut auto, 10_000, |r| r.model.phase == Phase::Lobby).await;
    drive(&mut rig, &mut auto, 600, |_| false).await;
    assert_eq!(rig.sent("play-again"), 1);
}

#[tokio::test]
async fn leaves_it_alone_after_the_user_declined() {
    let mut rig = Rig::new("auto-decline", fast(1.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("ready", false);
    let mut auto = auto(400);
    drive(&mut rig, &mut auto, 5_000, |r| r.model.ready.as_ref().is_some_and(|c| c.state == "InProgress")).await;
    rig.act(Intent::Decline);
    drive(&mut rig, &mut auto, 1_500, |_| false).await;
    assert_eq!((rig.sent("ready-check/accept"), rig.sent("ready-check/decline")), (0, 1));
}

#[tokio::test]
async fn off_means_no_writes() {
    let mut rig = Rig::new("auto-off", fast(1.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("ready", false);
    drive(&mut rig, &mut Auto::default(), 1_500, |_| false).await;
    assert_eq!(rig.sent("ready-check"), 0);
}

#[tokio::test]
async fn recommended_runes_are_saved_and_become_current() {
    let mut rig = Rig::new("runes", fast(1.0)).await;
    rig.reach_lobby().await;
    rig.until("符文数据", |m| !m.styles.is_empty() && !m.pages.is_empty()).await;
    let runes = insights::RuneSet {
        primary: 8000,
        sub: 8400,
        main: [8010, 9111, 9104, 8299],
        second: [8444, 8451],
        shards: [5008, 5008, 5011],
    };
    let before = rig.sent("/lol-perks/v1/pages");
    let intent = match runes.apply(&rig.model) {
        Ok(intent) => intent,
        Err(insights::RuneIssue::Full(pages)) => runes.overwrite(&rig.model, pages[0].0).unwrap(),
        Err(other) => panic!("{other:?}"),
    };
    rig.act(intent);
    rig.until("套用成功", |m| m.pages.iter().any(|p| p.name == insights::RUNE_PAGE && p.current)).await;
    assert_eq!(rig.sent("/lol-perks/v1/pages") - before, 1);
}
