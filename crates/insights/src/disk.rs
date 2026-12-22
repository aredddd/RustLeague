//! 公开统计数据的磁盘缓存。只存英雄数据，玩家战绩和凭据从不落盘。

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// 先写临时文件再改名，断电也不会留下半份。
pub(crate) fn write(path: &Path, bytes: &[u8]) -> bool {
    let Some(dir) = path.parent() else { return false };
    let temp = path.with_extension("tmp");
    std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&temp, bytes)).and_then(|_| std::fs::rename(&temp, path)).is_ok()
}

#[derive(Clone)]
pub(crate) struct Disk(pub Option<PathBuf>);

/// 一份缓存的位置：目录按“来源-版本”分，换版本整个目录作废。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub folder: String,
    pub name: String,
}

impl Disk {
    fn path(&self, place: &Place) -> Option<PathBuf> {
        Some(self.0.as_ref()?.join(&place.folder).join(format!("{}.json", place.name)))
    }

    /// 内容与存了多久。
    pub fn read(&self, place: &Place) -> Option<(Vec<u8>, Duration)> {
        let path = self.path(place)?;
        let at = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
        // 系统时间被往回调过时当作很旧
        let age = SystemTime::now().duration_since(at).unwrap_or(Duration::MAX);
        Some((std::fs::read(path).ok()?, age))
    }

    pub fn write(&self, place: &Place, bytes: &[u8]) {
        if let Some(path) = self.path(place) {
            write(&path, bytes);
        }
    }

    pub fn forget(&self, place: &Place) {
        if let Some(path) = self.path(place) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// 删掉某个来源里不在 `keep` 中的旧版本。
    pub fn prune(&self, source: &str, keep: &[String]) {
        let Some(Ok(list)) = self.0.as_ref().map(std::fs::read_dir) else { return };
        for entry in list.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let old = name.strip_prefix(source).and_then(|n| n.strip_prefix('-')).is_some_and(|v| !keep.iter().any(|k| k == v));
            if old && entry.path().is_dir() {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_patch_drops_only_that_sources_old_folders() {
        let root = std::env::temp_dir().join(format!("insights-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let disk = Disk(Some(root.clone()));
        let at = |folder: &str| Place { folder: folder.into(), name: "a".into() };
        for folder in ["opgg-16.23", "opgg-16.24", "qq-16.23", "latest"] {
            disk.write(&at(folder), b"1");
        }
        disk.prune("opgg", &["16.24".into()]);
        assert!(disk.read(&at("opgg-16.23")).is_none());
        for folder in ["opgg-16.24", "qq-16.23", "latest"] {
            assert_eq!(disk.read(&at(folder)).unwrap().0, b"1");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
