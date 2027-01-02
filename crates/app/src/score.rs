//! 对局双方数据表，战绩详情和结算页共用。

use gpui::{AnyElement, IntoElement, Rgba, SharedString, div, prelude::*, px, relative};
use insights::{GameRecord, Outcome};
use lcu::types::{EndOfGame, Game, Summoner};

use crate::{store::Store, theme::*, widgets::*};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub champion: i64,
    pub level: i64,
    pub name: String,
    pub me: bool,
    /// 点名字查他的战绩或赛后互动用，不显示。不知道就空着
    pub puuid: String,
    pub summoner_id: i64,
    pub game_name: String,
    pub tag_line: String,
    pub kda: [i64; 3],
    pub damage: i64,
    pub gold: i64,
    pub cs: i64,
    pub vision: i64,
    pub spells: [i64; 2],
    pub items: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub won: bool,
    pub ours: bool,
    pub lines: Vec<Line>,
}

/// `me` 用三种身份依次认人：不同时期的接口给的字段不全。
pub fn from_game(game: &Game, me: &Summoner) -> Vec<Side> {
    let mut sides: Vec<Side> = [100, 200]
        .into_iter()
        .map(|team| {
            let lines: Vec<(bool, Line)> = game
                .participants
                .iter()
                .filter(|p| p.team_id == team)
                .map(|p| {
                    let who =
                        game.participant_identities.iter().find(|i| i.participant_id == p.participant_id).map(|i| &i.player);
                    let s = &p.stats;
                    let line = Line {
                        champion: p.champion_id,
                        puuid: who.map_or(String::new(), |w| w.puuid.clone()),
                        summoner_id: who.map_or(0, |w| w.summoner_id),
                        game_name: who.map_or(String::new(), |w| w.game_name.clone()),
                        tag_line: who.map_or(String::new(), |w| w.tag_line.clone()),
                        level: s.champ_level,
                        name: who.map_or(String::new(), |w| w.display_name().to_string()),
                        me: who.is_some_and(|w| {
                            (!me.puuid.is_empty() && w.puuid == me.puuid)
                                || (me.summoner_id > 0 && w.summoner_id == me.summoner_id)
                        }),
                        kda: [s.kills, s.deaths, s.assists],
                        damage: s.total_damage_dealt_to_champions,
                        gold: s.gold_earned,
                        cs: s.cs(),
                        vision: s.vision_score,
                        spells: [p.spell1_id, p.spell2_id],
                        items: s.items().to_vec(),
                    };
                    (s.win, line)
                })
                .collect();
            Side {
                won: lines.iter().any(|l| l.0),
                ours: lines.iter().any(|l| l.1.me),
                lines: lines.into_iter().map(|l| l.1).collect(),
            }
        })
        .filter(|s| !s.lines.is_empty())
        .collect();
    sides.sort_by_key(|s| !s.ours);
    sides
}

fn eog_champion_level(p: &lcu::types::EogPlayer) -> i64 {
    let stat = p.stat("LEVEL");
    if stat > 0 { stat } else { p.stat("CHAMP_LEVEL") }
}

pub fn from_eog(eog: &EndOfGame) -> Vec<Side> {
    let mut sides: Vec<Side> = eog
        .teams
        .iter()
        .map(|t| Side {
            won: t.is_winning_team,
            ours: t.is_player_team,
            lines: t
                .players
                .iter()
                .map(|p| Line {
                    champion: p.champion_id,
                    puuid: p.puuid.clone(),
                    summoner_id: p.summoner_id,
                    game_name: if p.riot_id_game_name.is_empty() { p.summoner_name.clone() } else { p.riot_id_game_name.clone() },
                    tag_line: p.riot_id_tag_line.clone(),
                    level: eog_champion_level(p),
                    name: p.display_name().to_string(),
                    me: p.is_local_player || (p.summoner_id != 0 && p.summoner_id == eog.local_player.summoner_id),
                    kda: [p.stat("CHAMPIONS_KILLED"), p.stat("NUM_DEATHS"), p.stat("ASSISTS")],
                    damage: p.stat("TOTAL_DAMAGE_DEALT_TO_CHAMPIONS"),
                    gold: p.stat("GOLD_EARNED"),
                    cs: p.stat("MINIONS_KILLED") + p.stat("NEUTRAL_MINIONS_KILLED"),
                    vision: p.stat("VISION_SCORE"),
                    spells: [p.spell1_id, p.spell2_id],
                    items: p.items.clone(),
                })
                .collect(),
        })
        .collect();
    sides.sort_by_key(|s| !s.ours);
    sides
}

/// 数据层的一局。`puuid` 是正在看的那个人，他那边排前面。
pub fn from_record(game: &GameRecord, puuid: &str) -> Vec<Side> {
    let mut teams: Vec<i64> = game.players.iter().map(|p| p.team).collect();
    teams.sort_unstable();
    teams.dedup();
    let mut sides: Vec<Side> = teams
        .into_iter()
        .map(|team| {
            let mates = || game.players.iter().filter(|p| p.team == team);
            Side {
                won: mates().any(|p| p.outcome == Outcome::Win),
                ours: mates().any(|p| p.puuid == puuid),
                lines: mates()
                    .map(|p| Line {
                        champion: p.champion,
                        level: p.level,
                        name: p.name.clone(),
                        me: p.puuid == puuid,
                        puuid: p.puuid.clone(),
                        summoner_id: 0,
                        game_name: String::new(),
                        tag_line: String::new(),
                        kda: [p.kills, p.deaths, p.assists],
                        damage: p.damage,
                        gold: p.gold,
                        cs: p.cs,
                        vision: p.vision,
                        spells: p.spells,
                        items: p.items.to_vec(),
                    })
                    .collect(),
            }
        })
        .collect();
    sides.sort_by_key(|s| !s.ours);
    sides
}

pub fn kda_ratio([k, d, a]: [i64; 3]) -> String {
    if d == 0 && k + a > 0 { "完美".into() } else { format!("{:.1}", (k + a) as f64 / d.max(1) as f64) }
}

pub fn thousands(n: i64) -> String {
    if n >= 10_000 { format!("{:.1} 万", n as f64 / 10_000.) } else { n.to_string() }
}

/// `compact`：窄处使用，各列收窄但仍逐列对齐。`open` 给了就能点名字去看那个人的战绩。
pub fn table(store: &Store, sides: &[Side], compact: bool, open: Option<&dyn Fn(&Line) -> Click>) -> impl IntoElement {
    table_with_actions(store, sides, compact, open, None)
}

pub type RowActions<'a> = dyn Fn(&Line, bool) -> Option<AnyElement> + 'a;

/// 同 [`table`]，额外支持在每一行右侧挂载紧凑操作按钮（如结算页的点赞 / 加好友 / 举报）。
pub fn table_with_actions(
    store: &Store,
    sides: &[Side],
    compact: bool,
    open: Option<&dyn Fn(&Line) -> Click>,
    actions: Option<&RowActions<'_>>,
) -> impl IntoElement {
    let top = sides.iter().flat_map(|s| &s.lines).map(|l| l.damage).max().unwrap_or(1).max(1);
    col().max_w(px(1360.)).gap(px(18.)).children(sides.iter().map(|side| {
        let total = side.lines.iter().fold([0; 3], |t, l| [t[0] + l.kda[0], t[1] + l.kda[1], t[2] + l.kda[2]]);
        let gold: i64 = side.lines.iter().map(|l| l.gold).sum();
        let tint = if side.ours { ally() } else { foe() };
        col()
            .gap(px(3.))
            .child(
                row()
                    .h(px(28.))
                    .gap(GAP)
                    .child(bold(if side.ours { "己方" } else { "敌方" }, px(17.)).text_color(tint))
                    .child(note(if side.won { "胜" } else { "负" }))
                    .child(div().flex_1())
                    .child(note(format!("{} 击杀，{} 经济", total[0], thousands(gold)))),
            )
            .children(side.lines.iter().map(|l| line(store, l, side.ours, tint, top, compact, open, actions)))
    }))
}

#[allow(clippy::too_many_arguments)]
fn line(
    store: &Store,
    l: &Line,
    ours: bool,
    tint: Rgba,
    top: i64,
    compact: bool,
    open: Option<&dyn Fn(&Line) -> Click>,
    actions: Option<&RowActions<'_>>,
) -> impl IntoElement {
    let pick = |narrow: f32, wide: f32| px(if compact { narrow } else { wide });
    let bar = l.damage as f32 / top as f32;
    let extra = actions.and_then(|f| f(l, ours));
    row()
        .h(px(46.))
        .px(px(10.))
        .gap(pick(8., 12.))
        .rounded(RADIUS_S)
        .bg(if l.me { alpha(tint, 0.24) } else { alpha(ink0(), 0.8) })
        .child(div().relative().child(champion(store, l.champion, px(34.))).when(l.level > 0, |d| {
            d.child(
                div()
                    .absolute()
                    .right(px(-4.))
                    .bottom(px(-3.))
                    .px(px(3.))
                    .rounded(px(3.))
                    .bg(ink0())
                    .text_size(px(10.))
                    .text_color(fog())
                    .child(l.level.to_string()),
            )
        }))
        .child(col().gap(px(2.)).children(l.spells.iter().map(|&s| spell(store, s, px(16.)).rounded(px(3.)))))
        .child(
            col()
                .flex_1()
                .min_w(pick(60., 96.))
                .max_w(px(340.))
                .child(
                    div()
                        .id(SharedString::from(format!("who-{}-{}-{}", l.champion, l.summoner_id, l.puuid)))
                        .truncate()
                        .text_size(px(13.))
                        .text_color(if l.me { snow_hi() } else { snow() })
                        .child(l.name.clone())
                        .when_some(open.filter(|_| !l.me && !l.puuid.is_empty()), |d, open| {
                            d.cursor_pointer().hover(|s| s.text_color(gold())).on_click(open(l))
                        }),
                )
                .child(note(store.model.champion_name(l.champion).to_string()).text_color(mist()).truncate()),
        )
        .child(
            col()
                .flex_none()
                .w(pick(76., 84.))
                .items_center()
                .child(
                    bold(format!("{} / {} / {}", l.kda[0], l.kda[1], l.kda[2]), px(if compact { 14. } else { 16. }))
                        .whitespace_nowrap(),
                )
                .child(note(kda_ratio(l.kda)).text_size(px(11.)).text_color(mist())),
        )
        .child(
            col()
                .map(|d| if compact { d.flex_none().w(px(62.)) } else { d.flex_1().min_w(px(96.)) })
                .gap(px(4.))
                .child(div().text_size(px(12.)).text_color(fog()).child(format!("伤害 {}", thousands(l.damage))))
                .child(
                    div()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(ink3())
                        .child(div().h_full().rounded_full().bg(tint).w(relative(bar))),
                ),
        )
        .child(
            col()
                .flex_none()
                .w(pick(54., 72.))
                .items_end()
                .text_size(px(12.))
                .text_color(fog())
                .child(thousands(l.gold))
                .child(div().text_color(mist()).child(format!("补刀 {}", l.cs))),
        )
        .child(
            row()
                .flex_none()
                .gap(pick(2., 3.))
                .children((0..7).map(|i| item(store, l.items.get(i).copied().unwrap_or(0), pick(20., 26.)))),
        )
        .children(extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers() {
        assert_eq!(kda_ratio([5, 0, 3]), "完美");
        assert_eq!(kda_ratio([5, 4, 7]), "3.0");
        assert_eq!(thousands(9_999), "9999");
        assert_eq!(thousands(23_456), "2.3 万");
    }

    #[test]
    fn a_record_puts_the_searched_player_first() {
        let player =
            |puuid: &str, team, outcome| insights::PlayerRecord { puuid: puuid.into(), team, outcome, ..Default::default() };
        let game =
            GameRecord { players: vec![player("a", 100, Outcome::Win), player("b", 200, Outcome::Loss)], ..Default::default() };
        let sides = from_record(&game, "b");
        assert!(sides[0].ours && !sides[0].won && sides[0].lines[0].me);
        assert!(sides[1].won && !sides[1].lines[0].me);
    }

    #[test]
    fn own_team_comes_first() {
        let eog: EndOfGame = serde_json::from_value(serde_json::json!({ "teams": [
            { "teamId": 100, "isPlayerTeam": false, "isWinningTeam": false, "players": [] },
            { "teamId": 200, "isPlayerTeam": true, "isWinningTeam": true, "players": [{ "stats": { "CHAMPIONS_KILLED": 3 } }] }
        ]}))
        .unwrap();
        let sides = from_eog(&eog);
        assert!(sides[0].ours && sides[0].won);
        assert_eq!(sides[0].lines[0].kda, [3, 0, 0]);
    }

    #[test]
    fn eog_uses_in_game_champion_level_not_summoner_level() {
        let eog: EndOfGame = serde_json::from_value(serde_json::json!({ "teams": [
            {
                "teamId": 100,
                "isPlayerTeam": true,
                "isWinningTeam": true,
                "players": [
                    { "championId": 157, "level": 438, "stats": { "LEVEL": 17 } },
                    { "championId": 238, "level": 512, "stats": { "LEVEL": "16" } },
                    { "championId": 11, "level": 286, "stats": {} }
                ]
            }
        ]}))
        .unwrap();
        let sides = from_eog(&eog);
        assert_eq!(sides[0].lines[0].level, 17);
        assert_eq!(sides[0].lines[1].level, 16);
        assert_eq!(sides[0].lines[2].level, 0, "缺局内等级时绝不能退回显示召唤师等级");
    }
}
