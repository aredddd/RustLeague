//! 符文页编辑：保证任何时刻提交出去的都是合法组合。

use lcu::types::{PerkPage, PerkStyle};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuneDraft {
    /// 0 表示新建
    pub page_id: i64,
    pub name: String,
    pub primary: i64,
    pub sub: i64,
    /// 主系四行：基石加三行
    pub main: [i64; 4],
    /// 副系最多两个，来自不同行；先选的在前
    pub second: Vec<i64>,
    pub shards: [i64; 3],
    pub dirty: bool,
}

const SHARD: &str = "kStatMod";

fn rows(style: &PerkStyle, shards: bool) -> impl Iterator<Item = &Vec<i64>> {
    style.slots.iter().filter(move |s| (s.kind == SHARD) == shards).map(|s| &s.perks)
}

fn find(styles: &[PerkStyle], id: i64) -> Option<&PerkStyle> {
    styles.iter().find(|s| s.id == id)
}

impl RuneDraft {
    pub fn from_page(page: &PerkPage) -> Self {
        let perk = |i: usize| page.selected_perk_ids.get(i).copied().unwrap_or(0);
        Self {
            page_id: page.id,
            name: page.name.clone(),
            primary: page.primary_style_id,
            sub: page.sub_style_id,
            main: [perk(0), perk(1), perk(2), perk(3)],
            second: [perk(4), perk(5)].into_iter().filter(|&p| p > 0).collect(),
            shards: [perk(6), perk(7), perk(8)],
            dirty: false,
        }
    }

    pub fn set_primary(&mut self, styles: &[PerkStyle], id: i64) {
        let Some(style) = find(styles, id).filter(|_| id != self.primary) else { return };
        self.primary = id;
        self.main = [0; 4];
        if self.sub == id || !style.allowed_sub_styles.contains(&self.sub) {
            self.sub = style.allowed_sub_styles.first().copied().unwrap_or(0);
            self.second.clear();
        }
        self.dirty = true;
    }

    pub fn set_sub(&mut self, styles: &[PerkStyle], id: i64) {
        let allowed = find(styles, self.primary).is_some_and(|s| s.allowed_sub_styles.contains(&id));
        if allowed && id != self.sub {
            self.sub = id;
            self.second.clear();
            self.dirty = true;
        }
    }

    pub fn pick_main(&mut self, styles: &[PerkStyle], perk: i64) {
        let row = find(styles, self.primary).and_then(|s| rows(s, false).position(|r| r.contains(&perk)));
        if let Some(slot) = row.and_then(|r| self.main.get_mut(r)) {
            self.dirty |= *slot != perk;
            *slot = perk;
        }
    }

    /// 副系：同一行替换；已有两个不同行时，顶掉较早选的那个。
    pub fn pick_second(&mut self, styles: &[PerkStyle], perk: i64) {
        let Some(style) = find(styles, self.sub) else { return };
        let row_of = |p: i64| rows(style, false).position(|r| r.contains(&p));
        // 第 0 行是基石，副系不能选
        let Some(row) = row_of(perk).filter(|&r| r > 0) else { return };
        if self.second.contains(&perk) {
            return;
        }
        self.second.retain(|&p| row_of(p) != Some(row));
        if self.second.len() >= 2 {
            self.second.remove(0);
        }
        self.second.push(perk);
        self.dirty = true;
    }

    pub fn pick_shard(&mut self, row: usize, perk: i64) {
        if let Some(slot) = self.shards.get_mut(row) {
            self.dirty |= *slot != perk;
            *slot = perk;
        }
    }

    pub fn complete(&self) -> bool {
        self.primary > 0
            && self.sub > 0
            && self.second.len() == 2
            && self.main.iter().chain(&self.shards).all(|&p| p > 0)
    }

    pub fn perk_ids(&self) -> Vec<i64> {
        self.main.iter().chain(&self.second).chain(&self.shards).copied().collect()
    }
}

/// 主系的四行、副系的三行（去掉基石）、属性碎片三行。
pub fn main_rows(styles: &[PerkStyle], id: i64) -> Vec<Vec<i64>> {
    find(styles, id).map(|s| rows(s, false).cloned().collect()).unwrap_or_default()
}

pub fn shard_rows(styles: &[PerkStyle], id: i64) -> Vec<Vec<i64>> {
    find(styles, id).map(|s| rows(s, true).cloned().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lcu::types::PerkSlot;

    fn styles() -> Vec<PerkStyle> {
        let slot = |kind: &str, perks: &[i64]| PerkSlot { kind: kind.into(), perks: perks.to_vec(), ..Default::default() };
        let style = |id: i64, subs: &[i64]| PerkStyle {
            id,
            allowed_sub_styles: subs.to_vec(),
            slots: vec![
                slot("kKeyStone", &[id + 1, id + 2]),
                slot("kMixedRegularSplashable", &[id + 11, id + 12]),
                slot("kMixedRegularSplashable", &[id + 21, id + 22]),
                slot("kMixedRegularSplashable", &[id + 31, id + 32]),
                slot(SHARD, &[1, 2]),
                slot(SHARD, &[1, 3]),
                slot(SHARD, &[1, 4]),
            ],
            ..Default::default()
        };
        vec![style(8000, &[8100, 8200]), style(8100, &[8000, 8200]), style(8200, &[8000, 8100])]
    }

    fn full() -> RuneDraft {
        RuneDraft::from_page(&PerkPage {
            id: 1,
            primary_style_id: 8000,
            sub_style_id: 8100,
            selected_perk_ids: vec![8001, 8011, 8021, 8031, 8111, 8121, 1, 1, 1],
            ..Default::default()
        })
    }

    #[test]
    fn round_trips_selected_perks() {
        assert_eq!(full().perk_ids(), [8001, 8011, 8021, 8031, 8111, 8121, 1, 1, 1]);
        assert!(full().complete() && !full().dirty);
    }

    #[test]
    fn third_secondary_replaces_the_oldest() {
        let (s, mut d) = (styles(), full());
        d.pick_second(&s, 8131);
        assert_eq!(d.second, [8121, 8131]);
        d.pick_second(&s, 8122);
        assert_eq!(d.second, [8131, 8122], "同一行只能留一个");
    }

    #[test]
    fn secondary_rejects_keystones_and_other_styles() {
        let (s, mut d) = (styles(), full());
        d.pick_second(&s, 8101);
        d.pick_second(&s, 8211);
        assert_eq!(d.second, [8111, 8121]);
    }

    #[test]
    fn switching_primary_to_current_sub_picks_new_sub() {
        let (s, mut d) = (styles(), full());
        d.set_primary(&s, 8100);
        assert_eq!((d.primary, d.sub), (8100, 8000));
        assert!(!d.complete() && d.second.is_empty());
    }
}
