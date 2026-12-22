//! 对位出装、召唤师技能与符文。
//! 对比与取舍规则改写自 LeagueAkari 的 build-comparison（MIT，见 THIRD_PARTY_NOTICES.md）。

use flow::{Intent, Model, RuneDraft};

use crate::{
    Sample, Status,
    lane::Lane,
    opgg::{Build, RuneSet, Tally},
};

/// 少于这些场次说明不了对位，不显示。
const MIN_GAMES: u64 = 30;
/// 少于这些场次标为小样本。
const RELIABLE: u64 = 100;
const SHOWN: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadoutQuery {
    pub champion: i64,
    pub lane: Lane,
    /// 对手；没有就是通用出装
    pub versus: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice<T> {
    pub what: T,
    pub sample: Sample,
    pub pick_rate: f64,
    pub small: bool,
    /// 不分对手时的选取率
    pub usual: Option<f64>,
    /// 对上这个对手时明显选得更多，且不是样本少造成的
    pub favored: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section<T> {
    /// 对位样本不够，这里是通用推荐
    pub general: bool,
    pub options: Vec<Choice<T>>,
}

impl<T> Default for Section<T> {
    fn default() -> Self {
        Self { general: true, options: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadoutView {
    pub status: Status,
    pub query: Option<LoadoutQuery>,
    /// 我方对这个对手的胜率
    pub record: Option<Sample>,
    pub spells: Section<Vec<i64>>,
    pub starter: Section<Vec<i64>>,
    pub boots: Section<Vec<i64>>,
    pub core: Section<Vec<i64>>,
    pub late: Section<Vec<i64>>,
    pub runes: Section<RuneSet>,
    /// 例如 “Q > E > W”
    pub skills: Section<String>,
}

fn favored(row_rate: f64, games: u64, usual: f64) -> bool {
    if row_rate <= 0.0 || row_rate - usual < 0.05 {
        return false;
    }
    let deviation = (usual * (1.0 - usual) / (games as f64 / row_rate)).sqrt();
    row_rate - usual >= deviation * 2.0
}

fn section<T: Clone + PartialEq>(general: &[Tally<T>], versus: &[Tally<T>]) -> Section<T> {
    let choice = |row: &Tally<T>, usual: Option<f64>, favored: bool| Choice {
        what: row.what.clone(),
        sample: row.sample,
        pick_rate: row.pick_rate,
        small: row.sample.games < RELIABLE,
        usual,
        favored,
    };
    let mut usable: Vec<_> = versus.iter().filter(|r| r.sample.games >= MIN_GAMES).collect();
    if usable.is_empty() {
        let popular = general.iter().enumerate().filter(|(i, r)| *i == 0 || r.sample.games >= RELIABLE);
        let options = popular.take(SHOWN).map(|(_, r)| choice(r, Some(r.pick_rate), false)).collect();
        return Section { general: true, options };
    }
    usable.sort_by_key(|r| std::cmp::Reverse(r.sample.games));
    let options = usable.into_iter().map(|row| {
        let usual = general.iter().find(|g| g.what == row.what).map(|g| g.pick_rate);
        choice(row, usual, favored(row.pick_rate, row.sample.games, usual.unwrap_or(0.0)))
    });
    Section { general: false, options: options.enumerate().filter(|(i, c)| *i < SHOWN || c.favored).map(|(_, c)| c).collect() }
}

pub(crate) fn compare(query: LoadoutQuery, general: &Build, versus: Option<&Build>) -> LoadoutView {
    let empty = Build::default();
    let v = versus.unwrap_or(&empty);
    LoadoutView {
        status: Status::Ready,
        query: Some(query),
        record: query.versus.and_then(|foe| general.versus.get(&foe)).copied(),
        spells: section(&general.spells, &v.spells),
        starter: section(&general.starter, &v.starter),
        boots: section(&general.boots, &v.boots),
        core: section(&general.core, &v.core),
        late: section(&general.late, &v.late),
        runes: section(&general.runes, &v.runes),
        skills: section(&general.skills, &v.skills),
    }
}

/// 套用推荐符文时用的页名。再次套用会改写同名的页，不动用户自己的页。
pub const RUNE_PAGE: &str = "RustLeague 推荐";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuneIssue {
    /// 推荐里有客户端没有的符文，多半是版本不一致
    Outdated,
    /// 符文页满了。让用户从这些页里挑一页改写，再调用 [`RuneSet::overwrite`]
    Full(Vec<(i64, String)>),
}

impl RuneSet {
    /// 用户点了“套用”之后调用，把返回的动作交给 `Model::act`。本函数不发任何请求。
    pub fn apply(&self, model: &Model) -> Result<Intent, RuneIssue> {
        let ours = model.pages.iter().find(|p| p.is_editable && !p.is_temporary && p.name == RUNE_PAGE);
        match ours {
            Some(page) => self.overwrite(model, page.id),
            None if model.can_add_page => self.save(model, 0),
            None => {
                let editable = model.pages.iter().filter(|p| p.is_editable && !p.is_temporary);
                Err(RuneIssue::Full(editable.map(|p| (p.id, p.name.clone())).collect()))
            }
        }
    }

    /// 改写用户指定的那一页，包括页名。
    pub fn overwrite(&self, model: &Model, page: i64) -> Result<Intent, RuneIssue> {
        self.save(model, page)
    }

    fn save(&self, model: &Model, page_id: i64) -> Result<Intent, RuneIssue> {
        if !self.fits(model) {
            return Err(RuneIssue::Outdated);
        }
        Ok(Intent::SavePage(RuneDraft {
            page_id,
            name: RUNE_PAGE.into(),
            primary: self.primary,
            sub: self.sub,
            main: self.main,
            second: self.second.to_vec(),
            shards: self.shards,
            dirty: true,
        }))
    }

    /// 每个符文都在客户端给的对应行里。
    fn fits(&self, model: &Model) -> bool {
        let main = flow::runes::main_rows(&model.styles, self.primary);
        let sub = flow::runes::main_rows(&model.styles, self.sub);
        let shards = flow::runes::shard_rows(&model.styles, self.primary);
        let row = |perk: i64| sub.iter().skip(1).position(|r| r.contains(&perk));
        let each =
            |rows: &[Vec<i64>], perks: &[i64]| rows.len() == perks.len() && rows.iter().zip(perks).all(|(r, p)| r.contains(p));
        self.primary != self.sub
            && each(&main, &self.main)
            && each(&shards, &self.shards)
            && row(self.second[0]).is_some_and(|a| row(self.second[1]).is_some_and(|b| a != b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{opgg, opgg::tests::real};
    use lcu::types::{PerkPage, PerkStyle};

    fn query(versus: Option<i64>) -> LoadoutQuery {
        LoadoutQuery { champion: 266, lane: Lane::Top, versus }
    }

    #[test]
    fn real_matchup_uses_its_own_sample_where_it_can() {
        let general = opgg::build(real!("opgg-build-266-top")).unwrap();
        let versus = opgg::build(real!("opgg-build-266-top-54")).unwrap();
        let v = compare(query(Some(54)), &general, Some(&versus));
        assert!(!v.boots.general && !v.runes.general);
        assert!(v.core.general, "对位核心装只有几场，必须退回通用推荐");
        assert!(v.boots.options.iter().any(|o| o.what == [3111] && o.favored), "对上石头人水银鞋明显更多");
        assert!(v.record.unwrap().games > 0);
        assert!(!v.spells.options.is_empty());
    }

    #[test]
    fn without_opponent_everything_is_general() {
        let general = opgg::build(real!("opgg-build-266-top")).unwrap();
        let v = compare(query(None), &general, None);
        assert!(v.boots.general && v.record.is_none());
        assert!(v.runes.options.len() <= SHOWN && !v.runes.options.is_empty());
    }

    fn model() -> Model {
        let mut model = Model::default();
        model.styles = serde_json::from_str::<Vec<PerkStyle>>(include_str!("../../mock-lcu/data/styles.json")).unwrap();
        model.can_add_page = true;
        model
    }

    fn runes() -> RuneSet {
        opgg::build(real!("opgg-build-266-top")).unwrap().runes[0].what.clone()
    }

    #[test]
    fn applying_runes_never_touches_user_pages_silently() {
        let mut m = model();
        let page = |id: i64, name: &str| PerkPage { id, name: name.into(), is_editable: true, ..Default::default() };
        m.pages = vec![page(1, "我的征服者")];
        let id = |r: Result<Intent, RuneIssue>| match r.unwrap() {
            Intent::SavePage(d) => {
                assert!(d.complete());
                d.page_id
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(id(runes().apply(&m)), 0, "有空位就新建");
        m.can_add_page = false;
        assert_eq!(runes().apply(&m), Err(RuneIssue::Full(vec![(1, "我的征服者".into())])));
        assert_eq!(id(runes().overwrite(&m, 1)), 1);
        m.pages.push(page(2, RUNE_PAGE));
        assert_eq!(id(runes().apply(&m)), 2, "只改写自己建的页");
    }

    #[test]
    fn runes_the_client_does_not_know_are_refused() {
        let mut set = runes();
        set.main[2] = 1;
        assert_eq!(set.apply(&model()), Err(RuneIssue::Outdated));
        let mut set = runes();
        set.second[1] = set.second[0];
        assert_eq!(set.apply(&model()), Err(RuneIssue::Outdated));
    }
}
