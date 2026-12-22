//! 给玩家写的备注，只存在本机的一个文件里，不会发到任何地方。

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::disk;

/// 最多这么多个字，多出的截掉。
pub const NOTE_MAX: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    /// 写备注时他叫什么，方便以后在列表里认出来
    #[serde(default)]
    pub name: String,
    /// 最后修改时间，Unix 秒
    #[serde(default)]
    pub at: u64,
}

pub(crate) struct Notes {
    file: Option<PathBuf>,
    pub all: HashMap<String, Note>,
}

impl Notes {
    pub fn open(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().and_then(|f| std::fs::read(f).ok());
        let all = text.map(|t| serde_json::from_slice(&t));
        if let (Some(Err(_)), Some(file)) = (&all, &file) {
            // 文件坏了也不能覆盖，那是用户写的东西
            let _ = std::fs::rename(file, file.with_extension("broken.json"));
        }
        Self { file, all: all.and_then(Result::ok).unwrap_or_default() }
    }

    /// 空文字表示删除。返回是否存上了；没存上时内存里也不改，不让界面误以为成功。
    pub fn set(&mut self, puuid: &str, name: &str, text: &str) -> bool {
        let text: String = text.trim().chars().take(NOTE_MAX).collect();
        let mut next = self.all.clone();
        if text.is_empty() {
            next.remove(puuid);
        } else {
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            next.insert(puuid.into(), Note { text, name: name.into(), at });
        }
        let saved = self.file.as_ref().is_some_and(|f| serde_json::to_vec(&next).is_ok_and(|bytes| disk::write(f, &bytes)));
        if saved {
            self.all = next;
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("insights-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("notes.json")
    }

    #[test]
    fn survives_restart_and_empty_text_deletes() {
        let path = file("keep");
        let mut notes = Notes::open(Some(path.clone()));
        assert!(notes.set("p1", "甲#1", "  会玩打野  "));
        assert!(notes.set("p2", "乙#2", &"长".repeat(999)));
        let mut again = Notes::open(Some(path.clone()));
        assert_eq!(again.all["p1"].text, "会玩打野");
        assert_eq!(again.all["p2"].text.chars().count(), NOTE_MAX);
        assert!(again.set("p1", "", " "));
        assert!(!Notes::open(Some(path)).all.contains_key("p1"));
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let path = file("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{坏的").unwrap();
        assert!(Notes::open(Some(path.clone())).set("p", "", "新"));
        assert_eq!(std::fs::read_to_string(path.with_extension("broken.json")).unwrap(), "{坏的");
    }

    #[test]
    fn failing_to_save_is_reported() {
        let mut notes = Notes::open(None);
        assert!(!notes.set("p", "", "x") && notes.all.is_empty());
    }
}
