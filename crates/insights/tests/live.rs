//! 连真实的公开数据源各取一次，默认不跑。只在怀疑对方改了格式时手动运行：
//! `cargo test -p insights --test live -- --ignored --nocapture`

use std::time::{Duration, Instant};

use flow::{Board, Model, Phase};
use insights::*;
use serde_json::json;

fn picking(queue: i64, mine: i64, foe: i64) -> Model {
    let seat = |cell: i64, position: &str, champion: i64| json!({ "cellId": cell, "assignedPosition": position, "championId": champion });
    let session =
        json!({ "queueId": queue, "localPlayerCellId": 0, "myTeam": [seat(0, "top", mine)], "theirTeam": [seat(5, "", foe)] });
    let session = lcu::json::parse(session).unwrap();
    let mut model = Model::default();
    (model.connected, model.phase) = (true, Phase::ChampSelect);
    model.board = Some(Board::build(&session));
    model.session = Some(session);
    model
}

#[tokio::test]
#[ignore = "会联网"]
async fn real_sources_still_speak_the_same_format() {
    let (mut insights, updates) = Insights::spawn(Config::default());
    insights.observe(&picking(420, 54, 266));
    insights.hall(Some(103));
    let (limit, started) = (Instant::now() + Duration::from_secs(40), Instant::now());
    let (mut draft, mut loadout, mut hall) = (false, false, false);
    while !(draft && loadout && hall) {
        assert!(Instant::now() < limit, "推荐 {draft}，出装 {loadout}，海斗 {hall}");
        match tokio::time::timeout(Duration::from_secs(1), updates.recv()).await {
            Ok(Ok(Update::Draft(v))) => {
                draft = v.me().is_some_and(|m| m.matchup.is_some() && m.candidates.iter().any(|c| c.cn.is_some()))
            }
            Ok(Ok(Update::Loadout(v))) => loadout = v.status == Status::Ready && !v.runes.options.is_empty(),
            Ok(Ok(Update::Hall(v))) => {
                hall = v.build.as_ref().is_some_and(|b| b.status == Status::Ready && !b.augments.is_empty());
                if hall {
                    assert!(v.rates.is_empty() || v.rates.len() > 100);
                }
            }
            Ok(Ok(Update::Trace(line))) => println!("{:>5} 毫秒 {line}", started.elapsed().as_millis()),
            _ => {}
        }
    }
}
