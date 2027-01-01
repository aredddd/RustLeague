//! 大清单瘦身：皮肤、战利品、商城目录都是几兆的 JSON，界面只用其中几个字段。
//! 这里直接从字节流里挑字段，不先建整棵 JSON 树。

use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Value, value::RawValue};
use std::collections::HashMap;

use crate::types::{ArtEntry, CatalogItem, CatalogKey, CatalogPrice, CatalogSale, TftCosmetic};

pub const CATALOG: &str = "/lol-store/v1/catalog";
pub const SKINS: &str = "/lol-game-data/assets/v1/skins.json";
pub const LOOT: &str = "/lol-game-data/assets/v1/loot.json";
pub const WARDS: &str = "/lol-game-data/assets/v1/ward-skins.json";
pub const EMOTES: &str = "/lol-game-data/assets/v1/summoner-emotes.json";
pub const TFT_COMPANIONS: &str = "/lol-game-data/assets/v1/companions.json";
pub const TFT_MAP_SKINS: &str = "/lol-game-data/assets/v1/tftmapskins.json";
pub const TFT_DAMAGE_SKINS: &str = "/lol-game-data/assets/v1/tftdamageskins.json";

pub fn applies(uri: &str) -> bool {
    [CATALOG, SKINS, LOOT, WARDS, EMOTES, TFT_COMPANIONS, TFT_MAP_SKINS, TFT_DAMAGE_SKINS].contains(&uri)
}

/// 空字段一律当缺省值，后台常把字符串和数组填成 `null`。
fn soft<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Option::<T>::deserialize(d).map(Option::unwrap_or_default)
}

/// 坏一条只丢一条。
fn rows<T: DeserializeOwned>(raw: &[&RawValue]) -> Vec<T> {
    raw.iter().filter_map(|r| serde_json::from_str(r.get()).ok()).collect()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Skin {
    id: i64,
    #[serde(deserialize_with = "soft")]
    name: String,
    #[serde(deserialize_with = "soft")]
    tile_path: String,
    #[serde(deserialize_with = "soft")]
    splash_path: String,
    #[serde(deserialize_with = "soft")]
    chroma_path: String,
    #[serde(deserialize_with = "soft")]
    chromas: Vec<Skin>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct LootRow {
    #[serde(deserialize_with = "soft")]
    id: String,
    #[serde(deserialize_with = "soft")]
    name: String,
    #[serde(deserialize_with = "soft")]
    description: String,
    #[serde(deserialize_with = "soft")]
    image: String,
    #[serde(deserialize_with = "soft")]
    image_path: String,
}

#[derive(Deserialize)]
struct LootFile<'a> {
    #[serde(borrow, rename = "LootItems", default)]
    items: Vec<&'a RawValue>,
    #[serde(borrow, rename = "LootRecipes", default)]
    recipes: Vec<&'a RawValue>,
    #[serde(borrow, rename = "LootTables", default)]
    tables: Vec<&'a RawValue>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Pictured {
    id: i64,
    #[serde(deserialize_with = "soft")]
    name: String,
    #[serde(deserialize_with = "soft")]
    ward_image_path: String,
    #[serde(deserialize_with = "soft")]
    inventory_icon: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct TftRow {
    item_id: i64,
    id: i64,
    #[serde(deserialize_with = "soft")]
    content_id: String,
    #[serde(deserialize_with = "soft")]
    name: String,
    #[serde(deserialize_with = "soft")]
    loadouts_icon: String,
    level: i64,
    #[serde(deserialize_with = "soft")]
    species_name: String,
    #[serde(deserialize_with = "soft")]
    group_name: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Offer {
    #[serde(deserialize_with = "soft")]
    inventory_type: String,
    #[serde(deserialize_with = "soft")]
    sub_inventory_type: String,
    item_id: i64,
    active: Option<bool>,
    #[serde(deserialize_with = "soft")]
    prices: Vec<CatalogPrice>,
    #[serde(deserialize_with = "soft")]
    sale: Sale,
    #[serde(deserialize_with = "soft")]
    item_requirements: Vec<CatalogKey>,
    #[serde(deserialize_with = "soft")]
    localizations: HashMap<String, Text>,
    #[serde(deserialize_with = "soft")]
    release_date: Value,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Sale {
    start_date: Value,
    end_date: Value,
    #[serde(deserialize_with = "soft")]
    prices: Vec<CatalogPrice>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Text {
    #[serde(deserialize_with = "soft")]
    name: String,
}

pub fn reduce(uri: &str, bytes: &[u8]) -> Option<Value> {
    let list = |bytes| serde_json::from_slice::<Vec<&RawValue>>(bytes).ok();
    if uri == CATALOG {
        let items: Vec<CatalogItem> = rows::<Offer>(&list(bytes)?).into_iter().filter_map(offer).collect();
        return serde_json::to_value(items).ok();
    }
    if matches!(uri, TFT_COMPANIONS | TFT_MAP_SKINS | TFT_DAMAGE_SKINS) {
        let items: Vec<TftCosmetic> = rows::<TftRow>(&list(bytes)?)
            .into_iter()
            .filter_map(|r| {
                let item_id = if r.item_id > 0 { r.item_id } else { r.id };
                if item_id <= 0 {
                    return None;
                }
                let icon = if r.loadouts_icon.ends_with('/') { String::new() } else { r.loadouts_icon };
                let group_name = if r.species_name.is_empty() { r.group_name } else { r.species_name };
                Some(TftCosmetic {
                    item_id,
                    content_id: r.content_id,
                    name: r.name,
                    loadouts_icon: icon,
                    level: r.level,
                    group_name,
                })
            })
            .collect();
        return serde_json::to_value(items).ok();
    }
    let mut art: Vec<ArtEntry> = match uri {
        SKINS => {
            let map: HashMap<String, &RawValue> = serde_json::from_slice(bytes).ok()?;
            rows::<Skin>(&map.into_values().collect::<Vec<_>>()).into_iter().flat_map(skin).collect()
        }
        LOOT => {
            let file: LootFile = serde_json::from_slice(bytes).ok()?;
            let named = |kind: &'static str| {
                move |r: LootRow| ArtEntry {
                    key: format!("{kind}:{}", r.id),
                    name: if r.name.is_empty() { r.description } else { r.name },
                    image: if r.image.is_empty() { r.image_path } else { r.image },
                    splash: String::new(),
                }
            };
            let mut all: Vec<ArtEntry> = rows(&file.items).into_iter().map(named("loot")).collect();
            all.extend(rows(&file.tables).into_iter().map(named("loot")));
            all.extend(rows(&file.recipes).into_iter().map(named("recipe")));
            all.retain(|a| !a.name.is_empty() || !a.image.is_empty());
            all
        }
        WARDS | EMOTES => rows::<Pictured>(&list(bytes)?)
            .into_iter()
            .map(|p| ArtEntry {
                key: format!("{}:{}", if uri == WARDS { "ward" } else { "emote" }, p.id),
                name: p.name,
                image: if uri == WARDS { p.ward_image_path } else { p.inventory_icon },
                splash: String::new(),
            })
            .collect(),
        _ => return None,
    };
    // 有些表情没有图，路径只剩一个目录
    for entry in art.iter_mut().filter(|a| a.image.ends_with('/')) {
        entry.image.clear();
    }
    serde_json::to_value(art).ok()
}

fn skin(s: Skin) -> Vec<ArtEntry> {
    let entry = |id: i64, name, image, splash| ArtEntry { key: format!("skin:{id}"), name, image, splash };
    let mut all: Vec<ArtEntry> = s
        .chromas
        .into_iter()
        .map(|c| {
            let splash = if c.splash_path.is_empty() { s.splash_path.clone() } else { c.splash_path };
            let image = if c.chroma_path.is_empty() { c.tile_path } else { c.chroma_path };
            entry(c.id, c.name, image, splash)
        })
        .collect();
    all.push(entry(s.id, s.name, s.tile_path, s.splash_path));
    all
}

/// 下架的、没有价格的不留。
fn offer(o: Offer) -> Option<CatalogItem> {
    if o.active == Some(false) || o.prices.is_empty() || o.item_id <= 0 {
        return None;
    }
    let name = ["zh_CN", "zh_cn"].iter().find_map(|k| o.localizations.get(*k)).or(o.localizations.values().next());
    Some(CatalogItem {
        name: name.map(|t| t.name.clone()).unwrap_or_default(),
        inventory_type: o.inventory_type,
        sub_inventory_type: o.sub_inventory_type,
        item_id: o.item_id,
        prices: o.prices,
        sale: CatalogSale { start_date: o.sale.start_date, end_date: o.sale.end_date, prices: o.sale.prices },
        item_requirements: o.item_requirements,
        release_date: o.release_date,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(uri: &str, value: Value) -> Value {
        reduce(uri, value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn catalog_keeps_only_what_can_be_bought() {
        let list = run(
            CATALOG,
            json!([
                { "inventoryType": "CHAMPION_SKIN", "itemId": 86001, "active": true, "prices": [{ "currency": "RP", "cost": 4500, "discount": 0.0 }],
                  "localizations": { "zh_CN": { "name": "战神阿瑞斯", "description": null } }, "sale": null, "itemRequirements": null, "tags": ["x"] },
                { "inventoryType": "CHAMPION_SKIN", "itemId": 86002, "active": false, "prices": [{ "currency": "RP", "cost": 1 }] },
                { "inventoryType": "CHAMPION_SKIN", "itemId": 86003, "active": true, "prices": [] },
                { "itemId": "坏数据" }
            ]),
        );
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["name"], "战神阿瑞斯");
    }

    #[test]
    fn art_index_covers_skins_chromas_and_loot() {
        let skins = run(
            SKINS,
            json!({ "86001": { "id": 86001, "name": "战神阿瑞斯", "tilePath": "/t.jpg", "chromas": [{ "id": 86007, "name": "红", "chromaPath": "/c.png" }] },
                    "86000": { "id": 86000, "name": "盖伦", "tilePath": "/b.jpg", "chromas": null } }),
        );
        let find = |v: &Value, key: &str| v.as_array().unwrap().iter().find(|e| e["key"] == key).unwrap()["image"].clone();
        assert_eq!(find(&skins, "skin:86001"), "/t.jpg");
        assert_eq!(find(&skins, "skin:86007"), "/c.png");
        let loot = run(
            LOOT,
            json!({ "LootItems": [{ "id": "CHEST_generic", "name": "海克斯科技宝箱", "image": "/chest.png" }],
                    "LootRecipes": [{ "id": "X_FORGE", "description": "某样东西", "imagePath": null }] }),
        );
        assert_eq!(find(&loot, "loot:CHEST_generic"), "/chest.png");
        assert_eq!(loot.as_array().unwrap().len(), 2);
        let emotes = run(EMOTES, json!([{ "id": 1, "name": "无图", "inventoryIcon": "/lol-game-data/assets/" }]));
        assert_eq!(find(&emotes, "emote:1"), "");
    }

    #[test]
    fn tft_cosmetics_catalog_slims_cleanly() {
        let list = run(
            TFT_COMPANIONS,
            json!([
                { "itemId": 30001, "contentId": "c-1", "name": "羽饰骑士", "loadoutsIcon": "/a.png", "level": 2, "speciesName": "羽饰骑士" },
                { "id": 30002, "name": "河灵", "loadoutsIcon": "/lol-game-data/assets/", "level": 1 },
                { "itemId": 0, "name": "无效" }
            ]),
        );
        let arr = list.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["itemId"], 30001);
        assert_eq!(arr[0]["groupName"], "羽饰骑士");
        assert_eq!(arr[1]["itemId"], 30002);
        assert_eq!(arr[1]["loadoutsIcon"], "");
    }
}
