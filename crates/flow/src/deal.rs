//! 不可撤销的操作：开箱、合成、分解、重铸、购买、领取。
//!
//! 全程只允许一笔，步骤固定：
//! 1. 点按钮后先重新读取库存、余额和价格，据此写出确认单；
//! 2. 用户确认后再读一次，与确认单逐项比较，差一点就中止；
//! 3. 请求只发一次；
//! 4. 没收到回复就反复读取状态判断是否生效，绝不自动重发。

use std::collections::{BTreeMap, HashSet};

use lcu::{HttpError, Method, json::parse, types::*};
use serde_json::{Value, json};

use crate::{
    Millis,
    goods::{self, clean, loot_image, loot_name, offer_image, offer_name, price, uri},
    model::{Effect, Effects, Model, ToastKind},
};

#[derive(Clone, Debug, PartialEq)]
pub enum DealKind {
    /// 战利品配方；`picks` 按槽位顺序，每槽一个编号，第一个是发起的那件
    Craft {
        recipe: String,
        picks: Vec<String>,
    },
    Buy {
        kind: String,
        id: i64,
        currency: String,
    },
    Mission {
        id: String,
        groups: Vec<String>,
    },
    Grant {
        id: String,
        picks: Vec<String>,
    },
    /// 活动只提供“全部领取”，官方界面也是这样
    Track {
        event: String,
    },
}

/// 确认单上的一行。`id` 用来比较前后两次是否一致，名称和图只管显示。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub id: String,
    pub name: String,
    pub image: String,
    pub amount: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Balance {
    pub id: String,
    pub name: String,
    pub before: i64,
    pub after: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    pub title: String,
    pub verb: &'static str,
    pub spend: Vec<Line>,
    pub gain: Vec<Line>,
    /// 结果有随机性时说明
    pub random: Option<String>,
    pub balances: Vec<Balance>,
    pub warning: Option<String>,
}

impl Quote {
    /// 价格、数量、余额有任何不同都算变了。
    fn same(&self, other: &Self) -> bool {
        let lines = |l: &[Line]| l.iter().map(|l| (l.id.clone(), l.amount)).collect::<Vec<_>>();
        let balances = |b: &[Balance]| b.iter().map(|b| (b.id.clone(), b.before, b.after)).collect::<Vec<_>>();
        lines(&self.spend) == lines(&other.spend)
            && lines(&self.gain) == lines(&other.gain)
            && balances(&self.balances) == balances(&other.balances)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// 正在读取最新数据，准备确认单
    Reading,
    Confirm {
        since: Millis,
    },
    /// 用户已确认，发送前再核对一次
    Verifying,
    Sending {
        op: u64,
    },
    /// 没收到结果，正在核对有没有生效
    Checking {
        tries: u32,
        next: Option<Millis>,
        seen: bool,
    },
    /// 列出实际得到的东西；后台没给明细时为空
    Done(Vec<Line>),
    /// 确定没有执行
    Failed(String),
    /// 核对过也不能确定
    Unsure(String),
}

pub struct Deal {
    pub kind: DealKind,
    pub quote: Option<Quote>,
    pub step: Step,
    pending: HashSet<String>,
    /// 单件报价接口不可用，改用整份目录核价
    fallback: bool,
    /// 发送前记下的状态，用来判断有没有生效
    baseline: Vec<(String, i64)>,
    account: i64,
    refused: Option<String>,
}

impl Deal {
    pub fn over(&self) -> bool {
        matches!(self.step, Step::Done(_) | Step::Failed(_) | Step::Unsure(_))
    }

    /// 确认按钮现在能不能点。
    pub fn armed(&self, now: Millis) -> bool {
        matches!(self.step, Step::Confirm { since } if now >= since + ARM_MS)
    }

    /// 请求还没有发出去，可以随时取消。
    pub fn cancellable(&self) -> bool {
        matches!(self.step, Step::Reading | Step::Confirm { .. } | Step::Verifying)
    }

    fn reads(&self) -> Vec<String> {
        let mut list = Model::deal_reads(&self.kind);
        if self.fallback {
            list.retain(|u| !u.starts_with(PURCHASABLE));
            list.push(uri::CATALOG.into());
        }
        list
    }
}

const PURCHASABLE: &str = "/lol-purchase-widget/v1/purchasable-item";
pub(crate) const DEAL_BIT: u64 = 1 << 62;
/// 确认框弹出后这么久才接受确认，防止双击把第二下点在确认上。
pub const ARM_MS: Millis = 450;
const CHECK_EVERY: Millis = 2_000;
const CHECK_TRIES: u32 = 6;
const CHANGED: &str = "确认期间价格、数量或余额变了，没有执行。请重新打开看最新的数字";

impl Model {
    pub(crate) fn deal_open(&mut self, kind: DealKind, now: Millis, fx: &mut Effects) {
        if self.deal.as_ref().is_some_and(|d| !d.over()) {
            return;
        }
        if !self.connected {
            self.toast(ToastKind::Error, "没有连上客户端".into(), now);
            return;
        }
        if matches!(&kind, DealKind::Craft { picks, .. } if picks.is_empty()) {
            return;
        }
        self.deal = Some(Deal {
            kind,
            quote: None,
            step: Step::Reading,
            pending: HashSet::new(),
            fallback: false,
            baseline: Vec::new(),
            account: self.me.as_ref().map_or(0, |m| m.summoner_id),
            refused: None,
        });
        self.deal_reread(fx);
    }

    /// 用户点了确认。只有确认单已经显示一小会儿时才算数。
    pub(crate) fn deal_commit(&mut self, now: Millis, fx: &mut Effects) {
        let Some(deal) = &mut self.deal else { return };
        if !matches!(deal.step, Step::Confirm { since } if now >= since + ARM_MS) {
            return;
        }
        deal.step = Step::Verifying;
        self.deal_reread(fx);
    }

    pub(crate) fn deal_close(&mut self, fx: &mut Effects) {
        if self.deal.as_ref().is_some_and(|d| d.over() || d.cancellable()) {
            // 没买成多半是价格变了，页面上的旧价格也要跟着更新
            if matches!(&self.deal, Some(Deal { kind: DealKind::Buy { .. }, step: Step::Failed(_), .. })) {
                self.fetch(uri::CATALOG, fx);
                self.fetch(uri::WALLET, fx);
            }
            self.deal = None;
        }
    }

    /// 重新读取全部依据。先把版本号加一，之前在途的旧结果一律作废。
    fn deal_reread(&mut self, fx: &mut Effects) {
        let Some(deal) = &mut self.deal else { return };
        if let DealKind::Buy { kind, id, .. } = &deal.kind {
            self.goods.quotes.remove(&(kind.clone(), *id));
        }
        let reads = deal.reads();
        deal.pending = reads.iter().cloned().collect();
        for u in reads {
            self.bump(&u);
            self.fetch(&u, fx);
        }
    }

    /// 某个资源有了新结果。`ok` 为假表示没读到。
    pub(crate) fn deal_seen(&mut self, u: &str, ok: bool, now: Millis, fx: &mut Effects) {
        let Some(deal) = &mut self.deal else { return };
        if let Step::Confirm { .. } = deal.step {
            // 确认框开着时有推送更新，价格或库存变了就立刻作废
            if deal.reads().iter().any(|r| r == u) && ok {
                let old = deal.quote.clone();
                let same = matches!((self.deal_quote(now), old), (Ok(new), Some(old)) if new.same(&old));
                if !same {
                    self.deal_fail(CHANGED);
                }
            }
            return;
        }
        if !deal.pending.remove(u) {
            return;
        }
        let checking = matches!(deal.step, Step::Checking { .. });
        if u.starts_with(PURCHASABLE) && !checking {
            let DealKind::Buy { kind, id, currency } = &deal.kind else { return };
            let priced =
                ok && self.goods.quotes.get(&(kind.clone(), *id)).is_some_and(|q| q.item.owned || option(q, currency).is_some());
            if !priced {
                deal.fallback = true;
                deal.pending.insert(uri::CATALOG.into());
                self.bump(uri::CATALOG);
                self.fetch(uri::CATALOG, fx);
                return;
            }
        } else if !ok && !checking {
            self.deal_fail("读不到最新数据，没有执行");
            return;
        }
        if let Step::Checking { seen, .. } = &mut deal.step {
            // 报价接口在核对时不重要
            *seen |= ok && !u.starts_with(PURCHASABLE);
        }
        if deal.pending.is_empty() {
            self.deal_ready(now, fx);
        }
    }

    /// 依据都到齐了。
    fn deal_ready(&mut self, now: Millis, fx: &mut Effects) {
        let Some(deal) = &self.deal else { return };
        match deal.step {
            Step::Reading | Step::Verifying => {
                let verifying = deal.step == Step::Verifying;
                let quote = match self.deal_quote(now) {
                    Ok(quote) => quote,
                    Err(why) => return self.deal_fail(&why),
                };
                if verifying {
                    if self.deal.as_ref().and_then(|d| d.quote.as_ref()).is_none_or(|old| !old.same(&quote)) {
                        return self.deal_fail(CHANGED);
                    }
                    self.deal_send(&quote, fx);
                } else if let Some(deal) = &mut self.deal {
                    deal.quote = Some(quote);
                    deal.step = Step::Confirm { since: now };
                }
            }
            Step::Checking { tries, seen, .. } => {
                let done = seen && self.deal_took_effect();
                let Some(deal) = &mut self.deal else { return };
                if done {
                    deal.step = Step::Done(Vec::new());
                    self.deal_refresh(fx);
                } else if tries + 1 >= CHECK_TRIES {
                    let why = match (&deal.refused, seen) {
                        (_, false) => "没收到回复，也读不到最新状态。没有自动重发，请先到官方界面看一眼".to_string(),
                        (Some(why), _) => format!("没有生效：{why}"),
                        _ => "没收到回复。反复核对后没有看到变化，看来没有生效；没有自动重发".to_string(),
                    };
                    deal.step = Step::Unsure(why);
                } else {
                    deal.step = Step::Checking { tries: tries + 1, next: Some(now + CHECK_EVERY), seen: false };
                }
            }
            _ => {}
        }
    }

    fn deal_send(&mut self, quote: &Quote, fx: &mut Effects) {
        let baseline = self.deal_state();
        let Some(deal) = &mut self.deal else { return };
        let (method, path, body) = match &deal.kind {
            DealKind::Craft { recipe, picks } => {
                (Method::Post, format!("/lol-loot/v1/recipes/{recipe}/craft?repeat=1"), Some(json!(picks)))
            }
            DealKind::Buy { kind, id, currency } => {
                let cost = quote.spend.first().map_or(0, |l| l.amount);
                // 请求里带着确认单上的价格，后台那边对不上也会拒绝
                let body = json!({ "items": [{
                    "itemKey": { "inventoryType": kind, "itemId": id },
                    "purchaseCurrencyInfo": { "currencyType": currency, "price": cost, "purchasable": true },
                    "quantity": 1, "source": "cdp"
                }]});
                (Method::Post, "/lol-purchase-widget/v2/purchaseItems".into(), Some(body))
            }
            DealKind::Mission { id, groups } => {
                (Method::Put, format!("/lol-missions/v1/player/{id}"), Some(json!({ "rewardGroups": groups })))
            }
            DealKind::Grant { id, picks } => {
                let group = self.goods.grants.iter().find(|g| g.info.id == *id).map(|g| g.reward_group.id.clone());
                let body = json!({ "grantId": id, "rewardGroupId": group, "selections": picks });
                (Method::Post, format!("/lol-rewards/v1/grants/{id}/select"), Some(body))
            }
            DealKind::Track { event } => (Method::Post, uri::track(event, "claim-all"), None),
        };
        self.deal_seq += 1;
        let op = DEAL_BIT | self.deal_seq;
        deal.baseline = baseline;
        deal.step = Step::Sending { op };
        fx.push(Effect::Send { op, method, path, body });
    }

    pub(crate) fn deal_sent(&mut self, op: u64, result: Result<Value, HttpError>, now: Millis, fx: &mut Effects) {
        let Some(deal) = &mut self.deal else { return };
        if deal.step != (Step::Sending { op }) {
            return;
        }
        match result {
            Ok(body) => {
                let bought = body["transactions"].as_array().is_some_and(|t| !t.is_empty());
                if matches!(deal.kind, DealKind::Buy { .. }) && !bought {
                    return self.deal_check(None, now, fx);
                }
                let lines = match deal.kind {
                    DealKind::Craft { .. } => match parse::<LootUpdate>(body) {
                        Ok(update) => self.received(&update),
                        Err(_) => return self.deal_check(None, now, fx),
                    },
                    _ => deal.quote.as_ref().map(|q| q.gain.clone()).unwrap_or_default(),
                };
                if let Some(deal) = &mut self.deal {
                    deal.step = Step::Done(lines);
                }
                self.deal_refresh(fx);
                // 后台的已领状态会晚一两秒才更新
                self.goods_again = Some(now + CHECK_EVERY);
            }
            Err(HttpError::NotSent) => self.deal_fail("没有连上客户端，没有执行"),
            Err(HttpError::Status { status, message }) if status < 500 => {
                self.deal_fail(&format!("没有执行：{}", reason(&message)));
            }
            // 后台把余额不足等也报成 500，不能当作肯定没执行，一律核对
            Err(HttpError::Status { message, .. }) => self.deal_check(Some(reason(&message)), now, fx),
            Err(HttpError::Unknown | HttpError::BadBody) => self.deal_check(None, now, fx),
        }
    }

    fn deal_check(&mut self, refused: Option<String>, now: Millis, fx: &mut Effects) {
        if let Some(deal) = &mut self.deal {
            deal.refused = refused;
            deal.pending.clear();
            deal.step = Step::Checking { tries: 0, next: Some(now), seen: false };
        }
        self.deal_tick(now, fx);
    }

    pub(crate) fn deal_tick(&mut self, now: Millis, fx: &mut Effects) {
        if !self.connected {
            return;
        }
        if self.goods_again.is_some_and(|t| now >= t) {
            self.goods_again = None;
            self.deal_refresh(fx);
        }
        let me = self.me.as_ref().map(|m| m.summoner_id);
        let Some(deal) = &mut self.deal else { return };
        if let Step::Checking { tries, next: Some(at), seen } = deal.step
            && now >= at
            && let Some(me) = me
        {
            if me != deal.account {
                deal.step = Step::Unsure("重新登录后换了账号，无法核对上一笔有没有生效".into());
                return;
            }
            deal.step = Step::Checking { tries, next: None, seen };
            self.deal_reread(fx);
        }
    }

    pub(crate) fn deal_wake(&self, now: Millis) -> Option<Millis> {
        let check = match self.deal.as_ref()?.step {
            Step::Checking { next, .. } if self.me.is_some() => next,
            // 到点后要重绘一次，确认按钮才会亮起来
            Step::Confirm { since } if now < since + ARM_MS => Some(since + ARM_MS),
            _ => None,
        };
        [check, self.goods_again].into_iter().flatten().min().filter(|_| self.connected)
    }

    /// 断线：没发出去的作废，发出去了的等重连后核对。
    pub(crate) fn deal_offline(&mut self) {
        let Some(deal) = &mut self.deal else { return };
        match deal.step {
            Step::Reading | Step::Confirm { .. } | Step::Verifying => self.deal_fail("和客户端断开了，没有执行"),
            Step::Sending { .. } | Step::Checking { .. } => {
                deal.pending.clear();
                deal.step = Step::Checking { tries: 0, next: Some(0), seen: false };
            }
            _ => {}
        }
    }

    /// 对局开始时，还没确认的直接撤掉。
    pub(crate) fn deal_interrupt(&mut self, now: Millis) {
        if self.deal.as_ref().is_some_and(Deal::cancellable) {
            self.deal = None;
            self.toast(ToastKind::Info, "对局开始，刚才那笔没有执行".into(), now);
        }
    }

    fn deal_fail(&mut self, why: &str) {
        if let Some(deal) = &mut self.deal {
            deal.pending.clear();
            deal.step = Step::Failed(why.into());
        }
    }

    fn deal_refresh(&mut self, fx: &mut Effects) {
        let Some(deal) = &self.deal else { return };
        let reads = Self::deal_reads(&deal.kind);
        for u in reads.iter().filter(|u| !u.starts_with(PURCHASABLE) && !u.starts_with(uri::RECIPES)) {
            self.fetch(u, fx);
        }
    }

    // ------------------------------------------------------------ 是否生效

    /// 生效后一定会变小（或消失）的几个数。
    fn deal_state(&self) -> Vec<(String, i64)> {
        let g = &self.goods;
        let Some(deal) = &self.deal else { return Vec::new() };
        match &deal.kind {
            DealKind::Craft { picks, .. } => {
                picks.iter().collect::<HashSet<_>>().into_iter().map(|p| (p.clone(), g.stock(p))).collect()
            }
            DealKind::Buy { kind, id, .. } => vec![("missing".into(), !g.has(kind, *id) as i64)],
            DealKind::Mission { id, .. } => {
                let open = g.missions.iter().any(|m| m.id == *id && m.status == "SELECT_REWARDS");
                vec![("open".into(), open as i64)]
            }
            DealKind::Grant { id, .. } => vec![("open".into(), g.grants.iter().any(|x| x.info.id == *id) as i64)],
            DealKind::Track { event } => vec![("open".into(), self.track_ready(event).len() as i64)],
        }
    }

    fn deal_took_effect(&self) -> bool {
        let Some(deal) = &self.deal else { return false };
        let now = self.deal_state();
        // 材料可能同时被别处用掉，所以要求每一样都少了才算
        !deal.baseline.is_empty() && deal.baseline.iter().all(|(k, before)| now.iter().any(|(n, after)| n == k && after < before))
    }

    // ------------------------------------------------------------ 确认单

    fn deal_quote(&self, now: Millis) -> Result<Quote, String> {
        let Some(deal) = &self.deal else { return Err(String::new()) };
        match &deal.kind {
            DealKind::Craft { recipe, picks } => self.quote_craft(recipe, picks),
            DealKind::Buy { kind, id, currency } => self.quote_buy(kind, *id, currency, deal.fallback, now),
            DealKind::Mission { id, groups } => self.quote_mission(id, groups),
            DealKind::Grant { id, picks } => self.quote_grant(id, picks),
            DealKind::Track { event } => self.quote_track(event),
        }
    }

    fn line(&self, id: &str, amount: i64) -> Line {
        Line { id: id.into(), name: loot_name(&self.goods, id), image: loot_image(&self.goods, id), amount }
    }

    fn quote_craft(&self, recipe: &str, picks: &[String]) -> Result<Quote, String> {
        let g = &self.goods;
        let found = g.recipes.get(&picks[0]).and_then(|r| r.iter().find(|r| r.recipe_name == recipe));
        let found = found.ok_or("这个操作现在不能用了，没有执行")?;
        let slots = slots(found);
        if slots.len() != picks.len() {
            return Err("材料没有选齐，没有执行".into());
        }
        let mut need: BTreeMap<&str, i64> = BTreeMap::new();
        for (slot, pick) in slots.iter().zip(picks) {
            if !slot.loot_ids.contains(pick) {
                return Err(format!("{}不能用在这里，没有执行", loot_name(g, pick)));
            }
            *need.entry(pick).or_default() += slot.quantity.max(1);
        }
        for (id, amount) in &need {
            let have = g.stock(id);
            if have < *amount {
                return Err(format!("{}不够：需要 {amount}，只有 {have}。没有执行", loot_name(g, id)));
            }
        }
        // 按槽位顺序列出，同一件只列一行
        let mut spend: Vec<Line> = Vec::new();
        for pick in picks.iter().filter(|p| need.contains_key(p.as_str())) {
            if spend.iter().all(|l| l.id != *pick) {
                spend.push(self.line(pick, need[pick.as_str()]));
            }
        }
        let first = g.loot(&picks[0]).cloned().unwrap_or_default();
        let name = loot_name(g, &picks[0]);
        let mut gain: Vec<Line> = found
            .outputs
            .iter()
            .filter(|o| !o.loot_name.is_empty())
            .map(|o| self.line(&o.loot_name, o.quantity.max(1)))
            .collect();
        let (verb, title, random) = match found.kind.as_str() {
            "DISENCHANT" if gain.is_empty() => return Err("客户端没有说明能分解出什么，没有执行".into()),
            "DISENCHANT" => ("分解", format!("分解 {name}"), None),
            "UPGRADE" => {
                if first.redeemable_status == "ALREADY_OWNED" || first.item_status == "OWNED" {
                    return Err(format!("你已经拥有{name}，没有执行"));
                }
                let id = if first.upgrade_loot_name.is_empty() {
                    format!("{}_permanent", first.loot_id)
                } else {
                    first.upgrade_loot_name.clone()
                };
                gain = vec![Line { id, name: format!("{name}（永久）"), image: loot_image(g, &picks[0]), amount: 1 }];
                ("合成", format!("合成 {name}"), None)
            }
            "REROLL" => {
                ("重铸", format!("用 {} 件碎片重铸", picks.len()), Some("随机得到一件同类的永久物品，重铸前看不到结果".into()))
            }
            "OPEN" => ("打开", format!("打开 {name}"), Some("内容随机，打开后才知道".into())),
            _ => {
                let label = [&found.context_menu_text, &found.description].into_iter().find(|t| !t.is_empty());
                let label =
                    label.map(|t| clean(t)).or_else(|| gain.first().map(|l| l.name.clone())).unwrap_or_else(|| name.clone());
                if gain.is_empty() {
                    let image = g.art.get(&format!("recipe:{recipe}")).map(|a| a.image.clone()).unwrap_or_default();
                    gain.push(Line { id: recipe.into(), name: label.clone(), image, amount: 1 });
                }
                ("合成", format!("合成 {label}"), None)
            }
        };
        let mut balances: Vec<Balance> = need
            .iter()
            .map(|(id, amount)| Balance {
                id: id.to_string(),
                name: loot_name(g, id),
                before: g.stock(id),
                after: g.stock(id) - amount,
            })
            .collect();
        for out in gain.iter().filter(|l| l.id.starts_with("CURRENCY_") || l.id.starts_with("MATERIAL_")) {
            match balances.iter_mut().find(|b| b.id == out.id) {
                Some(b) => b.after += out.amount,
                None => {
                    let before = g.stock(&out.id);
                    balances.push(Balance { id: out.id.clone(), name: out.name.clone(), before, after: before + out.amount });
                }
            }
        }
        let warning = match first.redeemable_status.as_str() {
            "CHAMPION_NOT_OWNED" if found.kind == "UPGRADE" => Some("你还没有对应的英雄，合成后暂时用不了".to_string()),
            _ if found.kind == "DISENCHANT" && is_shard(&first) && first.redeemable_status != "ALREADY_OWNED" => {
                Some("这件你还没有永久拥有，分解后就不能再合成了".to_string())
            }
            _ => None,
        };
        Ok(Quote { title, verb, spend, gain, random, balances, warning })
    }

    fn quote_buy(&self, kind: &str, id: i64, currency: &str, fallback: bool, now: Millis) -> Result<Quote, String> {
        let g = &self.goods;
        let name = offer_name(self, kind, id);
        let owned = g.owned.get(kind).ok_or("读不到你已拥有的物品，没有执行")?;
        let quoted = g.quotes.get(&(kind.into(), id));
        if owned.contains(&id) || quoted.is_some_and(|q| q.item.owned) {
            return Err(format!("你已经拥有{name}，没有执行"));
        }
        let cost = if fallback {
            let item = g.offer(kind, id).ok_or("商城里已经没有这件了，没有执行")?;
            price(item, currency, self.epoch(now)).map(|p| p.0)
        } else {
            let q = quoted.ok_or("读不到最新价格，没有执行")?;
            if let Some(e) = q.validation_errors.iter().find(|e| !e.id.is_empty()) {
                return Err(format!("不能购买：{}", reason(&e.id)));
            }
            option(q, currency).filter(|p| p.purchasable).map(|p| p.price)
        };
        let cost = cost.filter(|c| *c > 0).ok_or("现在不能用这种货币购买，没有执行")?;
        let before = g.balance(currency).ok_or("读不到余额，没有执行")?;
        let money = money(currency);
        if before < cost {
            return Err(format!("{money}不够：需要 {cost}，只有 {before}。没有执行"));
        }
        let missing = g.offer(kind, id).and_then(|c| {
            c.item_requirements
                .iter()
                .find(|r| g.owned.get(&r.inventory_type).is_some_and(|s| !s.contains(&r.item_id)))
                .map(|r| offer_name(self, &r.inventory_type, r.item_id))
        });
        let loot = if currency == "IP" { "CURRENCY_champion" } else { "RP" };
        Ok(Quote {
            title: format!("购买 {name}"),
            verb: "购买",
            spend: vec![Line { id: currency.into(), name: money.into(), image: loot_image(g, loot), amount: cost }],
            gain: vec![Line { id: format!("{kind}:{id}"), name, image: offer_image(self, kind, id), amount: 1 }],
            random: None,
            balances: vec![Balance { id: currency.into(), name: money.into(), before, after: before - cost }],
            warning: missing.map(|m| format!("还缺前置物品：{m}，客户端可能会拒绝这次购买")),
        })
    }

    fn quote_mission(&self, id: &str, groups: &[String]) -> Result<Quote, String> {
        let found = self.goods.missions.iter().find(|m| m.id == id && m.status == "SELECT_REWARDS");
        let m = found.ok_or("这个任务现在没有可领的奖励，没有执行")?;
        let max = m.reward_strategy.select_max_group_count.max(1) as usize;
        if groups.is_empty() || groups.len() > max || groups.iter().any(|g| m.rewards.iter().all(|r| r.reward_group != *g)) {
            return Err("奖励没有选好，没有执行".into());
        }
        let gain = m.rewards.iter().filter(|r| r.reward_group.is_empty() || groups.contains(&r.reward_group)).map(|r| Line {
            id: format!("{}:{}", r.reward_type, r.item_id),
            name: clean(&r.description),
            image: if r.icon_url.is_empty() { r.small_icon_url.clone() } else { r.icon_url.clone() },
            amount: r.quantity.max(1),
        });
        Ok(claim(
            format!("领取 {}", clean(&m.title)),
            gain.collect(),
            m.rewards.iter().any(|r| !groups.contains(&r.reward_group) && !r.reward_group.is_empty()),
        ))
    }

    fn quote_grant(&self, id: &str, picks: &[String]) -> Result<Quote, String> {
        let found = self.goods.grants.iter().find(|g| g.info.id == id).ok_or("这份奖励已经不在了，没有执行")?;
        let group = &found.reward_group;
        let limit = &group.selection_strategy_config;
        let (low, high) = (limit.min_selections_allowed.max(1) as usize, limit.max_selections_allowed.max(1) as usize);
        if picks.len() < low || picks.len() > high || picks.iter().any(|p| group.rewards.iter().all(|r| r.id != *p)) {
            return Err("奖励没有选好，没有执行".into());
        }
        let gain: Vec<Line> = group
            .rewards
            .iter()
            .filter(|r| picks.contains(&r.id))
            .map(|r| Line {
                id: r.id.clone(),
                name: clean(&r.localizations.title),
                image: r.media.icon_url.clone(),
                amount: r.quantity.max(1),
            })
            .collect();
        let title = clean(&group.localizations.title);
        let title = if title.is_empty() { "领取奖励".into() } else { format!("领取 {title}") };
        Ok(claim(title, gain, picks.len() < group.rewards.len()))
    }

    /// 活动里现在就能领的奖励。
    pub fn track_ready(&self, event: &str) -> Vec<&TrackReward> {
        let Some(track) = self.goods.tracks.get(event) else { return Vec::new() };
        track.items.iter().chain(&track.bonus).flat_map(|i| &i.reward_options).filter(|r| r.state == "Unselected").collect()
    }

    fn quote_track(&self, event: &str) -> Result<Quote, String> {
        let entry = self.goods.events.iter().find(|e| e.event_id == event).ok_or("这个活动已经不在了，没有执行")?;
        let gain: Vec<Line> = self
            .track_ready(event)
            .into_iter()
            .map(|r| Line {
                id: r.reward_group_id.clone(),
                name: clean(&r.reward_name),
                image: r.thumb_icon_path.clone(),
                amount: 1,
            })
            .collect();
        if gain.is_empty() {
            return Err("现在没有可领的奖励，没有执行".into());
        }
        Ok(claim(format!("领取 {} 的全部奖励", clean(&entry.event_info.event_name)), gain, false))
    }

    fn received(&self, update: &LootUpdate) -> Vec<Line> {
        update
            .added
            .iter()
            .chain(&update.redeemed)
            .filter(|d| d.delta_count > 0)
            .map(|d| {
                let l = &d.player_loot;
                let own = if l.localized_name.is_empty() { &l.item_desc } else { &l.localized_name };
                let line = self.line(&l.loot_id, d.delta_count);
                Line {
                    name: if own.is_empty() { line.name } else { own.clone() },
                    image: if l.tile_path.starts_with("/lol-game-data/") { l.tile_path.clone() } else { line.image },
                    ..line
                }
            })
            .collect()
    }
}

fn claim(title: String, gain: Vec<Line>, choice: bool) -> Quote {
    let warning = choice.then(|| "几样里只能选这些，领取后不能改选".to_string());
    Quote { title, verb: "领取", gain, warning, ..Default::default() }
}

fn option<'a>(q: &'a Purchasable, currency: &str) -> Option<&'a PurchasePrice> {
    q.purchase_options.iter().flat_map(|o| &o.price_details).map(|d| &d.price).find(|p| p.currency_type == currency)
}

pub fn money(currency: &str) -> &'static str {
    if currency == "IP" { "蓝色精萃" } else { "点券" }
}

pub fn is_shard(l: &Loot) -> bool {
    l.kind.ends_with("_RENTAL")
}

/// 槽位按编号排好，和发送时的顺序一致。
pub fn slots(recipe: &LootRecipe) -> Vec<&LootSlot> {
    let mut list: Vec<_> = recipe.slots.iter().collect();
    list.sort_by_key(|s| s.slot_number);
    list
}

/// 从某一件出发能不能自动填满所有槽位。重铸要另选两件时返回空。
pub fn auto_picks(goods: &goods::Goods, recipe: &LootRecipe, from: &str) -> Option<Vec<String>> {
    if recipe.kind == "REROLL" {
        return None;
    }
    slots(recipe)
        .iter()
        .enumerate()
        .map(|(i, slot)| {
            if i == 0 && slot.loot_ids.iter().any(|l| l == from) {
                return Some(from.to_string());
            }
            // 有几种可用材料时用手上有的那种
            slot.loot_ids.iter().find(|l| goods.stock(l) >= slot.quantity).or(slot.loot_ids.first()).cloned()
        })
        .collect()
}

/// 后台的拒绝原因翻成大白话；认不出的原样带上错误码，方便反馈。
fn reason(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    let known = [
        ("notenoughcurrency", "余额不足"),
        ("insufficient", "余额不足"),
        ("alreadyowned", "你已经拥有它"),
        ("already_owned", "你已经拥有它"),
        ("missingrequireditems", "缺少前置物品（比如还没有对应的英雄或皮肤）"),
        ("price", "价格变了"),
        ("ratelimit", "操作太频繁，过一会儿再试"),
        ("max_quantity", "超过了限购数量"),
    ];
    known.iter().find(|(k, _)| lower.contains(k)).map_or_else(
        || if message.is_empty() { "后台拒绝，没有给出原因".into() } else { format!("后台拒绝（{message}）") },
        |(_, text)| text.to_string(),
    )
}

#[cfg(test)]
#[path = "deal_tests.rs"]
mod tests;
