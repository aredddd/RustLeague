//! 带玩家身份的读取。只有两个去处：本机客户端后台，和国服自己的战绩服务器。

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lcu::{LcuHttp, types::RankedStats};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::{
    Fault,
    input::real_puuid,
    net::{Net, Origin, Token, escape},
    players::{Live, Mastery, RECENT, Rank, Source, rank},
    record::{GameRecord, from_client, from_sgp},
    region::Region,
};

/// 战绩一页多少局。
pub const PAGE: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Me,
    Puuid(String),
    RiotId { name: String, tag: String },
}

impl Who {
    /// 解析用户输入的“名字#编号”。编号必须有，否则可能查到同名的别人。
    pub fn parse(text: &str) -> Option<Self> {
        let (name, tag) = text.trim().rsplit_once(['#', '＃'])?;
        let (name, tag) = (name.trim(), tag.trim());
        (!name.is_empty() && !tag.is_empty()).then(|| Self::RiotId { name: name.into(), tag: tag.into() })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HistoryQuery {
    pub who: Who,
    /// 空表示自己所在的大区
    pub region: Option<Region>,
    /// 从 0 开始
    pub page: usize,
    /// 只看某个模式，空表示全部
    pub queue: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Own {
    Live,
    Games(String),
    Rank(String),
    Mastery(String),
    Page(HistoryQuery),
}

#[derive(Clone, Debug)]
pub(crate) enum OwnFact {
    Live(Arc<Live>),
    Games(Arc<Vec<GameRecord>>, Source),
    Rank(Arc<Rank>),
    Mastery(Arc<Vec<Mastery>>),
    Page(Arc<Page>),
}

#[derive(Debug)]
pub(crate) struct Page {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub games: Arc<[GameRecord]>,
    pub more: bool,
    pub source: Source,
    pub home: bool,
}

/// 一次客户端连接。客户端换了就整个丢掉，令牌也跟着没了。
pub(crate) struct Client {
    http: LcuHttp,
    region: Mutex<Option<Region>>,
    token: Mutex<Option<Token>>,
    /// 战绩服务器连不上时先歇一会儿，免得每个玩家都等到超时
    down: Mutex<Option<Instant>>,
    sgp: Option<Origin>,
}

const REST: Duration = Duration::from_secs(60);

impl Client {
    pub fn new(http: LcuHttp, region: Option<Region>, sgp: Option<Origin>) -> Self {
        Self { http, region: Mutex::new(region), token: Mutex::default(), down: Mutex::default(), sgp }
    }

    async fn home(&self) -> Result<Region, Fault> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Me {
            platform_id: String,
            id: String,
        }
        let mut region = self.region.lock().await;
        if let Some(region) = *region {
            return Ok(region);
        }
        let me: Me = lcu::json::parse(self.http.get("/lol-chat/v1/me").await?).map_err(|_| Fault::BadData)?;
        let host = me.id.split_once('@').and_then(|(_, host)| host.split('.').next()).unwrap_or_default();
        *region = Region::parse(&me.platform_id).or_else(|| Region::parse(host));
        region.ok_or(Fault::Unsupported)
    }

    /// 十个人同时查时只读一次令牌。`bad` 是刚被拒绝的那个。
    async fn token(&self, bad: Option<&Token>) -> Result<Token, Fault> {
        #[derive(Deserialize)]
        struct Entitlements {
            #[serde(rename = "accessToken")]
            access: String,
        }
        let mut token = self.token.lock().await;
        if let Some(good) = token.as_ref().filter(|t| Some(*t) != bad) {
            return Ok(good.clone());
        }
        *token = None;
        let fresh: Entitlements = lcu::json::parse(self.http.get("/entitlements/v1/token").await?).map_err(|_| Fault::BadData)?;
        let fresh = Token(fresh.access);
        *token = Some(fresh.clone());
        Ok(fresh)
    }

    async fn sgp(&self, net: &Net, region: Region, path: &str) -> Result<Vec<u8>, Fault> {
        if self.down.lock().await.is_some_and(|at| at.elapsed() < REST) {
            return Err(Fault::Offline);
        }
        let origin = self.sgp.clone().unwrap_or_else(|| region.origin());
        let token = self.token(None).await?;
        let mut answer = net.get(&origin, path, Some(&token)).await;
        if matches!(answer, Err(Fault::Refused(401 | 403))) {
            // 令牌过期了，换新的再读一次
            let fresh = self.token(Some(&token)).await?;
            if fresh != token {
                answer = net.get(&origin, path, Some(&fresh)).await;
            }
        }
        if matches!(answer, Err(Fault::Offline | Fault::Timeout)) {
            *self.down.lock().await = Some(Instant::now());
        }
        answer
    }

    /// 按页取战绩。`region` 为空是自己的大区，只有自己的大区能退回客户端后台。
    async fn games(
        &self,
        net: &Net,
        puuid: &str,
        region: Option<Region>,
        (from, count): (usize, usize),
        queue: Option<i64>,
    ) -> Result<(Vec<GameRecord>, usize, Source, bool), Fault> {
        // 它要拼进路径，先确认没有别的字符
        if !real_puuid(puuid) {
            return Err(Fault::NotFound);
        }
        let known = self.home().await;
        let home = region.is_none() || region == known.ok();
        let remote = async {
            let region = region.map_or(known, Ok)?;
            let tag = queue.map(|q| format!("&tag=q_{q}")).unwrap_or_default();
            let path =
                format!("/match-history-query/v1/products/lol/player/{puuid}/SUMMARY?startIndex={from}&count={count}{tag}");
            from_sgp(&self.sgp(net, region, &path).await?)
        };
        let fault = match remote.await {
            Ok((games, total)) => return Ok((games, total, Source::Sgp, home)),
            Err(fault) => fault,
        };
        if !home {
            return Err(fault);
        }
        let last = from + count - 1;
        let path = format!("/lol-match-history/v1/products/lol/{puuid}/matches?begIndex={from}&endIndex={last}");
        let body = self.http.get_bytes(&path).await.map_err(|_| fault)?;
        let (mut games, total) = from_client(&body).map_err(|_| fault)?;
        games.retain(|g| queue.is_none_or(|q| g.queue == q));
        Ok((games, total, Source::Client, home))
    }

    async fn find(&self, name: &str, tag: &str) -> Result<String, Fault> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Found {
            puuid: String,
        }
        let path = format!("/lol-summoner/v1/alias/lookup?gameName={}&tagLine={}", escape(name), escape(tag));
        let found: Found = lcu::json::parse(self.http.get(&path).await?).map_err(|_| Fault::NotFound)?;
        if real_puuid(&found.puuid) { Ok(found.puuid) } else { Err(Fault::NotFound) }
    }

    pub async fn fetch(&self, net: &Net, key: &Own) -> Result<OwnFact, Fault> {
        Ok(match key {
            Own::Live => OwnFact::Live(Live::read(self.http.get("/lol-gameflow/v1/session").await?)?.into()),
            Own::Games(puuid) => {
                let (mut games, _, source, _) = self.games(net, puuid, None, (0, RECENT), None).await?;
                games.sort_by_key(|g| std::cmp::Reverse(g.at));
                OwnFact::Games(games.into(), source)
            }
            Own::Rank(puuid) => {
                let stats: RankedStats = lcu::json::parse(self.http.get(&format!("/lol-ranked/v1/ranked-stats/{puuid}")).await?)
                    .map_err(|_| Fault::BadData)?;
                OwnFact::Rank(rank(stats).into())
            }
            Own::Mastery(puuid) => {
                let list = self.http.get(&format!("/lol-champion-mastery/v1/{puuid}/champion-mastery")).await?;
                OwnFact::Mastery(lcu::json::parse::<Vec<Mastery>>(list).map_err(|_| Fault::BadData)?.into())
            }
            Own::Page(query) => {
                let puuid = match &query.who {
                    Who::Me => return Err(Fault::NoClient),
                    Who::Puuid(puuid) => puuid.clone(),
                    Who::RiotId { name, tag } => self.find(name, tag).await?,
                };
                let range = (query.page * PAGE, PAGE);
                let (mut games, total, source, home) = self.games(net, &puuid, query.region, range, query.queue).await?;
                games.sort_by_key(|g| std::cmp::Reverse(g.at));
                let (mut name, mut tag) = match &query.who {
                    Who::RiotId { name, tag } => (name.clone(), tag.clone()),
                    _ => Default::default(),
                };
                if let Some(p) = games.iter().find_map(|g| g.player(&puuid)).filter(|p| !p.name.is_empty()) {
                    (name, tag) = (p.name.clone(), p.tag.clone());
                }
                OwnFact::Page(Page { puuid, name, tag, games: games.into(), more: total >= PAGE, source, home }.into())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_needs_a_tag() {
        let id = |name: &str, tag: &str| Some(Who::RiotId { name: name.into(), tag: tag.into() });
        assert_eq!(Who::parse(" 某 人 # 12345 "), id("某 人", "12345"));
        assert_eq!(Who::parse("某人＃1"), id("某人", "1"));
        assert_eq!(Who::parse("某人"), None);
        assert_eq!(Who::parse("#1"), None);
    }
}
