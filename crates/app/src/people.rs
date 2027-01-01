//! 玩家近况的公用小件：近期胜负、组队标记、段位、常用英雄、备注框。选人、对局中和战绩页共用。

use gpui::{
    AnyElement, Bounds, Context, Div, Entity, IntoElement, Render, Rgba, Window, canvas, div, fill, point, prelude::*, px, size,
};
use insights::{Favorite, Outcome, Party, PlayerCard, RankLine, Sample, Status};

use crate::{
    champ::Fit,
    icons::{Icon, icon, named},
    input::{InputEvent, TextInput},
    insight::Insight,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

/// 数据没到或没有时的一句话；有数据时为空。
pub fn waiting(status: Status) -> Option<String> {
    match status {
        Status::Loading => Some("正在读取".into()),
        Status::Failed(why) => Some(why.to_string()),
        Status::Idle => Some("没有数据".into()),
        Status::Ready | Status::Stale(_) => None,
    }
}

/// 胜率和场次上下两行。样本小的整体压暗。
pub fn rate(sample: Sample, small: bool, fit: Fit) -> Div {
    let (strong, weak) = if small { (mist(), alpha(mist(), 0.8)) } else { (snow(), alpha(fog(), 1.)) };
    col()
        .flex_none()
        .items_end()
        .child(bold(text::percent(sample.win_rate), fit.p(14.)).line_height(fit.p(18.)).text_color(strong))
        .child(
            div()
                .whitespace_nowrap()
                .text_size(fit.p(12.))
                .line_height(fit.p(14.))
                .text_color(weak)
                .child(text::games(sample.games)),
        )
}

/// 近期胜负，新的在左。重开和中止画成灰的。一次画完，不给每一道单独建元素。
pub fn ticks(card: &PlayerCard, most: usize, fit: Fit) -> impl IntoElement + use<> {
    let marks: Vec<_> = card
        .recent
        .iter()
        .take(most)
        .map(|g| match g.outcome {
            Outcome::Win => (ally(), 10.),
            Outcome::Loss => (foe(), 6.),
            _ => (mist(), 4.),
        })
        .collect();
    let wide = (marks.len() as f32 * 8. - 2.).max(0.);
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            for (i, (tint, high)) in marks.into_iter().enumerate() {
                let at = point(b.left() + fit.p(8. * i as f32), b.bottom() - fit.p(high));
                window.paint_quad(fill(Bounds::new(at, size(fit.p(6.), fit.p(high))), tint).corner_radii(px(1.)));
            }
        },
    )
    .flex_none()
    .w(fit.p(wide))
    .h(fit.p(10.))
}

/// 每队一种颜色，同色的是一起的。
fn party_color(id: u8) -> Rgba {
    [gold(), ally(), warn(), essence()][(id as usize).saturating_sub(1) % 4]
}

/// 组队标记。推断出来的写“可能组队”。
pub fn party(party: Party, fit: Fit) -> Div {
    row()
        .flex_none()
        .gap(fit.p(4.))
        .text_size(fit.p(12.))
        .line_height(fit.p(14.))
        .whitespace_nowrap()
        .text_color(fog())
        .child(div().size(fit.p(8.)).rounded_full().bg(party_color(party.id)))
        .child(if party.sure { "组队" } else { "可能组队" })
}

/// 近期胜率、KDA、连胜连败，一行字。
pub fn summary(card: &PlayerCard) -> String {
    let t = &card.total;
    if t.games == 0 {
        return "近期没有对局".into();
    }
    let streak = match card.streak {
        3.. => format!("，{} 连胜", card.streak),
        ..=-3 => format!("，{} 连败", -card.streak),
        _ => String::new(),
    };
    format!("{} 场 {:.0}%，KDA {:.1}{streak}", t.games, t.win_rate() * 100., t.kda())
}

pub fn rank_text(line: Option<&RankLine>) -> String {
    line.map_or("未定级".into(), |r| format!("{} {} 点", text::rank(&r.tier, &r.division), r.points))
}

/// 5V5 段位加胜率与场次，用于选人和对局中双方名单。
pub fn rank_detail(line: Option<&RankLine>) -> String {
    let Some(r) = line else { return "未定级".into() };
    let games = r.wins + r.losses;
    if games > 0 {
        format!("{} {} 点 · {} 场 {}%", text::rank(&r.tier, &r.division), r.points, games, r.wins * 100 / games)
    } else {
        rank_text(Some(r))
    }
}

/// 常用英雄：头像，下面是近期场次和胜率；近期没打过的只写成就等级。
pub fn favorites(store: &Store, list: &[Favorite], fit: Fit) -> Div {
    row().items_start().justify_between().children(list.iter().take(5).map(|f| {
        let (first, second) = match f.recent.games {
            0 => (format!("{} 级", f.level), String::new()),
            n => (format!("{:.0}%", f.recent.win_rate() * 100.), format!("{n} 场")),
        };
        let line = |text: String, tint| div().text_size(fit.p(12.)).line_height(fit.p(15.)).text_color(tint).child(text);
        let cell = col()
            .id(("favorite", f.champion as u64))
            .w(fit.p(54.))
            .items_center()
            .child(face(store, f.champion, fit.p(36.), fit.p(6.)))
            .child(line(first, if f.recent.games > 0 { snow() } else { fog() }))
            .child(line(second, mist()));
        named(cell, store.model.champion_name(f.champion).to_string())
    }))
}

/// 对局中名单里的一行。
pub fn line(store: &Store, card: &PlayerCard, fit: Fit) -> AnyElement {
    let name = match (card.hidden, card.name.is_empty()) {
        (true, _) => "隐藏身份".to_string(),
        (_, true) => store.model.champion_name(card.champion).to_string(),
        _ => card.name.clone(),
    };
    let solo = card.rank.as_ref().map(|r| rank_detail(r.solo.as_ref().or(r.flex.as_ref())));
    row()
        .h(fit.p(64.))
        .px(fit.p(12.))
        .gap(fit.p(12.))
        .rounded(RADIUS)
        .bg(if card.me { alpha(ink3(), 0.85) } else { glass() })
        .border_1()
        .border_color(alpha(snow(), 0.07))
        .child(face(store, card.champion, fit.p(44.), fit.p(6.)))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(fit.p(2.))
                .child(
                    row()
                        .gap(fit.p(8.))
                        .child(bold(name, fit.p(15.)).truncate().text_color(snow_hi()))
                        .children(card.party.map(|p| party(p, fit)))
                        .children(card.note.as_ref().map(|n| note(n.text.clone()).truncate().text_color(warn()))),
                )
                .child(note(solo.unwrap_or_default()).truncate()),
        )
        .child(
            col()
                .flex_none()
                .items_end()
                .gap(fit.p(5.))
                .when(card.status != Status::Loading && !card.hidden, |d| d.child(note(summary(card))))
                .child(ticks(card, 20, fit)),
        )
        .into_any_element()
}

/// 写备注的一行框。回车或点勾保存，清空再保存就是删掉。没存上时字留着。
pub struct NoteBox {
    insight: Entity<Insight>,
    input: Entity<TextInput>,
    /// 写给谁：编号只用来存，不显示
    who: (String, String),
    saved: String,
}

impl NoteBox {
    pub fn new(insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("备注", cx));
        cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Submit => this.save(cx),
            InputEvent::Changed => cx.notify(),
        })
        .detach();
        cx.observe(&insight, |this, _, cx| this.sync(cx)).detach();
        Self { insight, input, who: Default::default(), saved: String::new() }
    }

    pub fn show(&mut self, puuid: &str, name: &str, cx: &mut Context<Self>) {
        if self.who.0 != puuid {
            self.who = (puuid.into(), name.into());
            self.saved.clear();
            self.input.update(cx, |i, cx| i.set_text("", cx));
            self.sync(cx);
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let now = self.insight.read(cx).notes.get(&self.who.0).map(|n| n.text.clone()).unwrap_or_default();
        if now != self.saved {
            // 正在改的字不要冲掉
            let untouched = self.input.read(cx).text() == self.saved;
            self.saved = now.clone();
            if untouched {
                self.input.update(cx, |i, cx| i.set_text(now, cx));
            }
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().trim().to_string();
        let (puuid, name) = self.who.clone();
        if !puuid.is_empty() {
            self.insight.update(cx, |i, _| i.note(&puuid, &name, &text));
        }
    }
}

impl Render for NoteBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let changed = self.input.read(cx).text().trim() != self.saved;
        let failed = changed && self.insight.read(cx).unsaved;
        row()
            .h(px(40.))
            .rounded(px(8.))
            .bg(alpha(ink0(), 0.8))
            .border_1()
            .border_color(if failed { foe() } else { ink3() })
            .text_size(px(14.))
            .child(div().flex_1().min_w_0().px(px(12.)).child(self.input.clone()))
            .when(failed, |d| d.child(div().flex_none().text_color(foe_hi()).child("没存上")))
            .when(changed, |d| {
                let yes = row()
                    .id("save-note")
                    .size(px(38.))
                    .flex_none()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(ink2()))
                    .child(icon(Icon::Yes, px(18.), gold()))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
                d.child(named(yes, "保存备注"))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use insights::Tally;

    #[test]
    fn summary_only_mentions_real_streaks() {
        let total = Tally { games: 20, wins: 12, kills: 60, deaths: 40, assists: 60 };
        let card = |streak| PlayerCard { total, streak, ..Default::default() };
        assert_eq!(summary(&card(2)), "20 场 60%，KDA 3.0");
        assert_eq!(summary(&card(-4)), "20 场 60%，KDA 3.0，4 连败");
        assert_eq!(summary(&PlayerCard::default()), "近期没有对局");
    }

    #[test]
    fn rank_detail_includes_games_and_win_rate() {
        let r = RankLine { tier: "EMERALD".into(), division: "II".into(), points: 58, wins: 87, losses: 79 };
        assert_eq!(rank_detail(Some(&r)), "流光翡翠 II 58 点 · 166 场 52%");
        assert_eq!(rank_detail(None), "未定级");
    }
}
