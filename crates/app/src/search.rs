//! 英雄搜索：称号、名字、英文名、全拼和拼音首字母都能命中。

use lcu::types::Champion;
use pinyin::ToPinyin;

pub fn matches(c: &Champion, query: &str) -> bool {
    let query = query.to_lowercase().replace(' ', "");
    [&c.name, &c.description].into_iter().any(|text| {
        text.contains(&query) || {
            let (mut full, mut initials) = (String::new(), String::new());
            for p in text.as_str().to_pinyin().flatten() {
                full.push_str(p.plain());
                initials.push_str(p.first_letter());
            }
            full.contains(&query) || initials.contains(&query)
        }
    }) || c.alias.to_lowercase().contains(&query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_every_common_way() {
        let c = Champion {
            name: "德玛西亚之力".into(), description: "盖伦".into(), alias: "Garen".into(), ..Default::default()
        };
        for q in ["盖伦", "德玛", "gailun", "gl", "dmxy", "GAREN", "gar"] {
            assert!(matches(&c, q), "{q}");
        }
        assert!(!matches(&c, "亚索"));
    }
}
