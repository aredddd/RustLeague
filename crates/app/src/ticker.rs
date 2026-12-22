//! 每秒走一格的小文字：排队计时、惩罚倒计时。自成视图，只有它自己重绘；不需要时没有定时器。

use std::time::Duration;

use gpui::{AnyElement, Context, Entity, IntoElement, Render, Task, Window, div, prelude::*};

use crate::store::Store;

type Face = Box<dyn Fn(&Store) -> Option<AnyElement>>;

pub struct Ticker {
    store: Entity<Store>,
    /// 返回空表示现在不用走，也就不会再设定时器
    face: Face,
    next: Option<Task<()>>,
}

impl Ticker {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>, face: impl Fn(&Store) -> Option<AnyElement> + 'static) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store, face: Box::new(face), next: None }
    }
}

impl Render for Ticker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let face = (self.face)(self.store.read(cx));
        self.next = face.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
        });
        div().children(face)
    }
}
