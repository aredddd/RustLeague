//! 确认单：不可撤销的操作都从这里过。写清花掉什么、得到什么、余额变成多少。

use flow::{
    Intent, Step,
    deal::{Balance, Deal, DealKind, Line, Quote},
};
use gpui::{AnyElement, Context, Div, Entity, IntoElement, Render, Window, div, prelude::*, px};

use crate::{store::Store, text::grouped, theme::*, widgets::*};

pub struct DealView {
    store: Entity<Store>,
}

const SHOWN: usize = 8;

impl DealView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn line(&self, line: &Line, sign: &str, tint: gpui::Rgba, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        row()
            .gap(px(12.))
            .child(pic(store.thumb(&line.image), &line.name, px(46.), RADIUS_S))
            .child(div().flex_1().min_w_0().line_clamp(2).child(line.name.clone()))
            .child(bold(format!("{sign}{}", grouped(line.amount)), px(20.)).text_color(tint))
    }

    fn column(&self, title: &'static str, lines: Vec<Div>, more: usize, extra: Option<&String>) -> Div {
        col()
            .flex_1()
            .min_w_0()
            .gap(px(12.))
            .child(note(title))
            .children(lines)
            .when(more > 0, |d| d.child(note(format!("还有 {more} 件"))))
            .children(extra.map(|t| div().text_color(fog()).child(t.clone())))
    }

    fn sheet(&self, quote: &Quote, cx: &Context<Self>) -> Div {
        let lines =
            |list: &[Line], sign: &str, tint| list.iter().take(SHOWN).map(|l| self.line(l, sign, tint, cx)).collect::<Vec<_>>();
        let spend = lines(&quote.spend, "−", foe_hi());
        let gain = lines(&quote.gain, "+", ally());
        col()
            .gap(px(22.))
            .child(
                row()
                    .items_start()
                    .gap(px(36.))
                    .when(!spend.is_empty(), |d| {
                        d.child(self.column("花掉", spend, quote.spend.len().saturating_sub(SHOWN), None))
                            .child(div().w(px(1.)).h_full().min_h(px(60.)).bg(ink3()))
                    })
                    .child(self.column("得到", gain, quote.gain.len().saturating_sub(SHOWN), quote.random.as_ref())),
            )
            .when(!quote.balances.is_empty(), |d| {
                d.child(col().gap(px(7.)).p(px(14.)).rounded(RADIUS_S).bg(ink0()).children(quote.balances.iter().map(balance)))
            })
            .children(quote.warning.as_ref().map(|w| div().text_color(warn()).child(w.clone())))
    }
}

fn balance(b: &Balance) -> Div {
    let shown = if b.id.starts_with("CURRENCY_") || matches!(b.id.as_str(), "IP" | "RP") { "余额" } else { "数量" };
    row()
        .gap(px(10.))
        .child(div().flex_1().min_w_0().truncate().text_color(fog()).child(format!("{} {shown}", b.name)))
        .child(bold(grouped(b.before), px(17.)).text_color(fog()))
        .child(div().text_color(mist()).child("→"))
        .child(bold(grouped(b.after), px(17.)).text_color(snow_hi()))
}

/// 做完就少掉东西、而且拿不回来的，用危险色。
fn destroys(deal: &Deal) -> bool {
    matches!((&deal.kind, &deal.quote), (DealKind::Craft { .. }, Some(q)) if matches!(q.verb, "分解" | "重铸"))
}

impl Render for DealView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let Some(deal) = &store.model.deal else { return div().into_any_element() };
        let verb = deal.quote.as_ref().map_or("执行", |q| q.verb);
        let title = deal.quote.as_ref().map_or("正在核对最新数据".to_string(), |q| q.title.clone());
        let tone = if destroys(deal) { Tone::Danger } else { Tone::Gold };
        let sheet = || deal.quote.as_ref().map(|q| self.sheet(q, cx).into_any_element());
        let close = |label: &'static str, tone| hero_button("deal-close", label, tone, Some(self.act(Intent::CloseDeal)));
        let message = |text: String, tint| Some(div().text_size(size::LEAD).text_color(tint).child(text).into_any_element());
        // (标题, 内容, 按钮左边的说明, 按钮)
        type Parts = (String, Option<AnyElement>, String, Vec<gpui::Stateful<Div>>);
        let (title, body, hint, buttons): Parts = match &deal.step {
            Step::Reading => {
                (title, message("读取库存、余额和价格…".into(), fog()), String::new(), vec![close("取消", Tone::Quiet)])
            }
            Step::Confirm { .. } => {
                let go = deal.armed(store.now()).then(|| self.act(Intent::Commit));
                (
                    title,
                    sheet(),
                    "确认后不能撤销".into(),
                    vec![close("取消", Tone::Outline), hero_button("deal-go", format!("确认{verb}"), tone, go)],
                )
            }
            Step::Verifying => {
                (title, sheet(), "再核对一次价格和余额…".into(), vec![hero_button("deal-go", "核对中…", tone, None)])
            }
            Step::Sending { .. } => {
                (title, sheet(), "已经发出，只发这一次".into(), vec![hero_button("deal-go", format!("正在{verb}…"), tone, None)])
            }
            Step::Checking { .. } => (
                "没收到回复，正在核对".into(),
                message("正在读取最新库存判断刚才那次有没有生效。不会自动重发。".into(), warn()),
                title,
                vec![hero_button("deal-go", "核对中…", tone, None)],
            ),
            Step::Done(got) => {
                let body = if got.is_empty() {
                    message("核对过了，刚才那次已经生效。".into(), ally())
                } else {
                    let lines = got.iter().take(SHOWN).map(|l| self.line(l, "+", ally(), cx)).collect();
                    Some(self.column("得到", lines, got.len().saturating_sub(SHOWN), None).into_any_element())
                };
                (format!("{verb}完成"), body, String::new(), vec![close("好", Tone::Gold)])
            }
            Step::Failed(why) => {
                ("没有执行".into(), message(why.clone(), foe_hi()), String::new(), vec![close("知道了", Tone::Outline)])
            }
            Step::Unsure(why) => {
                ("请留意结果".into(), message(why.clone(), warn()), String::new(), vec![close("知道了", Tone::Outline)])
            }
        };
        // 顶边的颜色和确认按钮一致：红边就是会毁掉东西
        let edge = if tone == Tone::Danger { foe() } else { gold() };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(alpha(ink0(), 0.82))
            .flex()
            .items_center()
            .justify_center()
            .child(enter(
                "deal",
                col()
                    .w(px(640.))
                    .max_h(px(720.))
                    .p(px(30.))
                    .gap(px(24.))
                    .rounded(RADIUS)
                    .bg(ink1())
                    .border_t_2()
                    .border_color(edge)
                    .shadow_lg()
                    .child(bold(title, px(30.)).text_color(snow_hi()).line_clamp(2))
                    .child(div().id("deal-body").flex_1().min_h_0().overflow_y_scroll().children(body))
                    .child(row().gap(px(12.)).child(div().flex_1().min_w_0().child(note(hint))).children(buttons)),
            ))
            .into_any_element()
    }
}
