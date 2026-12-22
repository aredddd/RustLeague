//! 选人时贴在座位和备战席上的小字：近期胜负、组队、备注、胜率，还有对面的分路。
//! 单独一层，盖在选人页上面：数据陆续到达时，选人页本身不用重画。
//! 位置全是写死的，没有数据就空着，什么都不会挪动。

use gpui::{Context, Div, Entity, IntoElement, Render, Window, div, prelude::*, px};
use insights::{EnemyPick, FEW_BASE, Lane, LaneFrom};

use crate::{
    champ::{BENCH, Fit, SEAT_STEP, SEAT_TOP},
    icons::named,
    insight::Insight,
    people,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

/// 座位里人名那一列的左边
const NAMES: f32 = 158.;

pub struct Crew {
    store: Entity<Store>,
    insight: Entity<Insight>,
    /// 正在改分路的那个对手
    editing: Option<i64>,
    /// 上次画的时候，选人数据里和这一层有关的部分
    seen: Vec<i64>,
    /// 同上，数据里和这一层有关的部分：在看谁、海斗和玩家数据换过几次、对面是谁
    data: (Option<i64>, u32, u32, Vec<EnemyPick>),
}

impl Crew {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let now = print(store.read(cx));
            if now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&insight, |this, insight, cx| {
            let i = insight.read(cx);
            let now = (i.focus, i.turns.hall, i.turns.players, i.draft.enemies.clone());
            if now != this.data {
                this.data = now;
                cx.notify();
            }
        })
        .detach();
        Self { store, insight, editing: None, seen: vec![], data: Default::default() }
    }

    /// 截图工具用。
    pub fn edit(&mut self, cell: i64, cx: &mut Context<Self>) {
        self.editing = Some(cell);
        cx.notify();
    }

    /// 自己人一行：头像可以点，名字上面是备注，下面是近期胜负。
    fn ally(&self, nth: usize, seat: &flow::Seat, fit: Fit, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let insight = self.insight.read(cx);
        let top = SEAT_TOP + 3. + SEAT_STEP * nth as f32;
        let looking = insight.seat(self.store.read(cx)).is_some_and(|s| s.cell == seat.cell && !s.me);
        let cell = seat.cell;
        let ring = if looking { alpha(snow(), 1.) } else { alpha(snow(), 0.) };
        let face = div()
            .id(("look", cell as u64))
            .absolute()
            .left(fit.p(59.))
            .top(fit.p(top + 5.))
            .size(fit.p(84.))
            .rounded_full()
            .border(px(2.))
            .border_color(ring)
            .cursor_pointer()
            .hover(|s| s.border_color(alpha(snow(), 0.7)))
            .on_click(cx.listener(move |this, _, _, cx| this.insight.update(cx, |i, cx| i.look(cell, cx))));
        let mut out = vec![face.into_any_element()];
        if let Some(sample) = insight.hall.rate(seat.champion) {
            out.push(
                pill(sample.win_rate, sample.games < FEW_BASE, fit)
                    .left(fit.p(77.))
                    .w(fit.p(48.))
                    .top(fit.p(top + 74.))
                    .into_any_element(),
            );
        }
        let Some(card) = insight.card(cell).filter(|c| !c.hidden) else { return out };
        let line = |y: f32| {
            row()
                .absolute()
                .left(fit.p(NAMES))
                .w(fit.p(fit.side() - NAMES - 6.))
                .top(fit.p(top + y))
                .h(fit.p(14.))
                .overflow_hidden()
        };
        if let Some(saved) = card.note.as_ref().filter(|_| !card.me) {
            let words = div().min_w_0().truncate().text_size(fit.p(12.)).line_height(fit.p(14.)).text_color(warn());
            out.push(line(1.).child(words.child(saved.text.clone())).into_any_element());
        }
        let share = (card.total.games > 0).then(|| {
            div()
                .text_size(fit.p(12.))
                .line_height(fit.p(14.))
                .text_color(fog())
                .child(format!("{:.0}%", card.total.win_rate() * 100.))
        });
        out.push(
            line(79.)
                .gap(fit.p(7.))
                .child(people::ticks(card, 10, fit))
                .children(share)
                .children(card.party.map(|p| people::party(p, fit)))
                .into_any_element(),
        );
        out
    }

    /// 对面的分路。推测的标出来，点开就地改。
    fn enemy(&self, nth: usize, pick: &EnemyPick, fit: Fit, cx: &Context<Self>) -> gpui::AnyElement {
        let cell = pick.cell;
        let side = fit.p(40.).max(px(40.));
        let base = row().absolute().top(fit.p(SEAT_TOP + 3. + SEAT_STEP * nth as f32 + 22.)).left(fit.p(fit.w - fit.side() + 8.));
        if self.editing == Some(cell) {
            return base
                .occlude()
                // 正好盖住名字，不碰头像
                .w(fit.p(fit.side() - 8. - 109.))
                .justify_between()
                .h(fit.p(50.))
                .rounded(fit.p(8.))
                .bg(ink2())
                .children(Lane::ALL.map(|which| {
                    let on = pick.lane == Some(which);
                    let button = row()
                        .id(("to-lane", which as u64))
                        .size(side)
                        .justify_center()
                        .cursor_pointer()
                        .rounded(fit.p(8.))
                        .hover(|s| s.bg(ink3()))
                        .child(lane(position(which), fit.p(22.), if on { gold() } else { snow() }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.editing = None;
                            // 再点已经指定的那一路，就恢复自动
                            let mine = on
                                && this
                                    .insight
                                    .read(cx)
                                    .draft
                                    .enemies
                                    .iter()
                                    .any(|e| e.cell == cell && e.lane_from == Some(LaneFrom::User));
                            this.insight.read(cx).lane(cell, (!mine).then_some(which));
                            cx.notify();
                        }));
                    named(button, which.label())
                }))
                .into_any_element();
        }
        let guess = pick.lane_from == Some(LaneFrom::Guess);
        let label = pick.lane.map_or("分路", |l| l.label());
        let button = col()
            .id(("enemy-lane", cell as u64))
            .occlude()
            .w(side)
            .h(fit.p(50.))
            .items_center()
            .justify_center()
            .gap(fit.p(2.))
            .rounded(fit.p(8.))
            .cursor_pointer()
            .hover(|s| s.bg(ink2()))
            .child(lane(pick.lane.map_or("", position), fit.p(22.), if guess { mist() } else { fog() }))
            .when(guess, |d| d.child(div().text_size(fit.p(12.)).line_height(fit.p(14.)).text_color(mist()).child("推测")))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.editing = Some(cell);
                cx.notify();
            }));
        base.child(named(button, label)).into_any_element()
    }

    /// 备战席头像下沿的胜率。
    fn bench(&self, fit: Fit, cx: &Context<Self>) -> Vec<Div> {
        let hall = &self.insight.read(cx).hall;
        let session = self.store.read(cx).model.session.as_ref().filter(|s| s.bench_enabled);
        let Some(session) = session.filter(|_| hall.mode.is_some()) else { return vec![] };
        let list = &session.bench_champions;
        // 和备战席自己的排法一致：两端对齐，间隔均分
        let step = (fit.centre - 78. - 62.) / (list.len().max(BENCH) as f32 - 1.);
        list.iter()
            .enumerate()
            .filter_map(|(i, b)| {
                let sample = hall.rate(b.champion_id)?;
                let left = fit.side() + 39. + step * i as f32;
                Some(pill(sample.win_rate, sample.games < FEW_BASE, fit).left(fit.p(left)).w(fit.p(62.)).top(fit.p(56.)))
            })
            .collect()
    }
}

/// 压在头像下沿的胜率。
fn pill(rate: f64, small: bool, fit: Fit) -> Div {
    div()
        .absolute()
        .h(fit.p(18.))
        .rounded(fit.p(5.))
        .bg(alpha(ink0(), 0.82))
        .text_center()
        .text_size(fit.p(13.))
        .line_height(fit.p(18.))
        .text_color(if small { mist() } else { snow() })
        .child(text::percent(rate))
}

/// 自绘分路图标认的写法。
pub fn position(lane: Lane) -> &'static str {
    match lane {
        Lane::Top => "TOP",
        Lane::Jungle => "JUNGLE",
        Lane::Mid => "MIDDLE",
        Lane::Bot => "BOTTOM",
        Lane::Support => "UTILITY",
    }
}

/// 谁坐在哪、备战席有谁。会话每秒都在变，这些不变就不用重画。
fn print(store: &Store) -> Vec<i64> {
    let model = &store.model;
    let Some(board) = &model.board else { return vec![] };
    let seats = board.allies.iter().chain(&board.enemies).flat_map(|s| [s.cell, s.champion]);
    let bench = model.session.iter().filter(|s| s.bench_enabled).flat_map(|s| &s.bench_champions).map(|b| b.champion_id);
    seats.chain([-1]).chain(bench).collect()
}

impl Render for Crew {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let store = self.store.read(cx);
        let Some(board) = &store.model.board else { return div() };
        let draft = &self.insight.read(cx).draft;
        let enemies = board.enemies.iter().enumerate().filter_map(|(i, s)| {
            let pick = draft.enemies.iter().find(|e| e.cell == s.cell && e.champion == s.champion)?;
            Some(self.enemy(i, pick, fit, cx))
        });
        div()
            .relative()
            .size_full()
            .children(self.bench(fit, cx))
            .children(board.allies.iter().enumerate().flat_map(|(i, s)| self.ally(i, s, fit, cx)))
            .children(enemies)
    }
}
