//! 英雄的排序与搜索：按称号拼音排；称号、名字、英文名、全拼和拼音首字母都能搜到。

use lcu::types::Champion;
use pinyin::ToPinyin;

/// 一个英雄事先算好的排序依据和可搜的文字，打字时不用每次重算拼音。
pub struct Entry {
    pub id: i64,
    /// 每个字的拼音（带声调）和字本身，和官方客户端同一个顺序
    order: Vec<(&'static str, char)>,
    words: Vec<String>,
}

/// 全部英雄，已按拼音排好。
pub fn index<'a>(champions: impl Iterator<Item = &'a Champion>) -> Vec<Entry> {
    let mut list: Vec<Entry> = champions.filter(|c| c.id > 0).map(entry).collect();
    list.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.cmp(&b.id)));
    list
}

fn entry(c: &Champion) -> Entry {
    let mut words = vec![c.alias.to_lowercase()];
    for text in [&c.name, &c.description] {
        let (mut full, mut initials) = (String::new(), String::new());
        for p in text.as_str().to_pinyin().flatten() {
            full.push_str(p.plain());
            initials.push_str(p.first_letter());
        }
        words.extend([text.to_lowercase(), full, initials]);
    }
    words.retain(|w| !w.is_empty());
    let title = if c.name.is_empty() { &c.alias } else { &c.name };
    let order = title.chars().map(|ch| (ch.to_pinyin().map_or("", |p| p.with_tone_num_end()), ch)).collect();
    Entry { id: c.id, order, words }
}

/// 只查一个英雄时用（商城）。
pub fn matches(c: &Champion, query: &str) -> bool {
    entry(c).matches(&clean(query))
}

/// 输入法组字时会在音节之间插入撇号或空格，一并去掉，没上屏的拼音也能直接搜。
pub fn clean(query: &str) -> String {
    query.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '’' | '‘')).flat_map(char::to_lowercase).collect()
}

impl Entry {
    /// `query` 须先经过 [`clean`]。
    pub fn matches(&self, query: &str) -> bool {
        self.words.iter().any(|w| w.contains(query))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn champion(id: i64, name: &str) -> Champion {
        Champion { id, name: name.into(), ..Default::default() }
    }

    #[test]
    fn finds_by_every_common_way() {
        let c = entry(&Champion {
            id: 86,
            name: "德玛西亚之力".into(),
            description: "盖伦".into(),
            alias: "Garen".into(),
            ..Default::default()
        });
        for q in ["盖伦", "德玛", "gailun", "gl", "dmxy", "GAREN", "gar", "gai'lun", "gai lun"] {
            assert!(c.matches(&clean(q)), "{q}");
        }
        assert!(!c.matches("亚索"));
    }

    /// 顺序照国服官方客户端的真机截图。
    #[test]
    fn sorts_like_the_official_client() {
        let want = [
            "暗黑元首",
            "暗夜猎手",
            "暗裔剑魔",
            "傲之追猎者",
            "奥术先驱",
            "百裂冥犬",
            "暴怒骑士",
            "暴走萝莉",
            "爆破鬼才",
            "北地之怒",
            "冰晶凤凰",
            "冰霜女巫",
            "不羁之悦",
            "不落魔锋",
            "不灭狂雷",
            "不破之誓",
            "不屈之枪",
            "不祥之刃",
            "布隆",
            "残月之肃",
            "潮汐海灵",
            "惩戒之箭",
            "炽炎雏龙",
        ];
        let list: Vec<Champion> = want.iter().enumerate().rev().map(|(i, n)| champion(i as i64 + 1, n)).collect();
        let got: Vec<&str> = index(list.iter()).iter().map(|e| want[e.id as usize - 1]).collect();
        assert_eq!(got, want);
    }
}
