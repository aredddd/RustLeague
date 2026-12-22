//! 宽容的 JSON 解析。后台经常把字符串或数组字段填成 `null`，也随版本增减字段；
//! 先把 `null` 去掉，再配合各类型上的 `#[serde(default)]`，就不会因为一个空字段整屏失效。

use serde::de::DeserializeOwned;
use serde_json::Value;

pub fn strip_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            map.values_mut().for_each(strip_nulls);
        }
        Value::Array(items) => {
            items.retain(|v| !v.is_null());
            items.iter_mut().for_each(strip_nulls);
        }
        _ => {}
    }
}

/// 失败时返回出错字段的路径，不包含字段内容。
pub fn parse<T: DeserializeOwned>(mut value: Value) -> Result<T, String> {
    strip_nulls(&mut value);
    serde_path_to_error::deserialize(value).map_err(|e| format!("字段 {} 的格式变了", e.path()))
}

/// 列表里坏一条只丢一条，不影响其余。
pub fn parse_list<T: DeserializeOwned>(value: Value) -> Vec<T> {
    match value {
        Value::Array(items) => items.into_iter().filter_map(|v| parse(v).ok()).collect(),
        _ => Vec::new(),
    }
}
