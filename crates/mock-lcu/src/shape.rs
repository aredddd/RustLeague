//! 写请求的字段类型校验。类型抄自公开的接口定义：
//! - https://github.com/dysolix/hasagi-types （16.21，由客户端自己的 /help 生成）
//! - https://github.com/MingweiSamuel/lcu-schema
//!
//! 只校验带了的字段：国服在用的 LeagueAkari 也只带一部分字段，不带是允许的。
//! 真后台对空值和多余字段怎么处理没有查到，这里空值按类型不对算，多余的字段放过。

use serde_json::{Value, json};

enum Shape {
    Text,
    /// 可为空字符串或 `null` 的文字（例如自定义房间密码）
    OptionText,
    Flag,
    I32,
    I64,
    U64,
    List(&'static Shape),
    Object(&'static [(&'static str, Shape)]),
    /// 接口定义里没有写类型
    Any,
}
use Shape::*;

const CHAT: Shape = Object(&[
    ("id", Text),
    ("type", Text),
    ("fromSummonerId", U64),
    ("fromPuuid", Text),
    ("fromId", Text),
    ("fromPid", Text),
    ("fromObfuscatedSummonerId", U64),
    ("fromObfuscatedPuuid", Text),
    ("body", Text),
    ("timestamp", Text),
    ("isHistorical", Flag),
]);
const LOBBY: Shape = Object(&[
    ("queueId", I32),
    ("isCustom", Flag),
    (
        "customGameLobby",
        Object(&[
            ("lobbyName", Text),
            ("lobbyPassword", OptionText),
            ("hidePublicly", Flag),
            (
                "configuration",
                Object(&[
                    ("gameMode", Text),
                    ("gameMutator", Text),
                    ("gameServerRegion", Text),
                    ("mapId", I32),
                    ("mutators", Object(&[("id", I64)])),
                    ("spectatorPolicy", Text),
                    ("spectatorDelayEnabled", Flag),
                    ("hidePublicly", Flag),
                    ("aramMapMutator", Text),
                    ("teamSize", I32),
                ]),
            ),
        ]),
    ),
]);
const POSITIONS: Shape = Object(&[("firstPreference", Text), ("secondPreference", Text)]);
const INVITES: Shape = List(&Object(&[
    ("invitationId", Text),
    ("toSummonerId", U64),
    ("toPuuid", Text),
    ("state", Text),
    ("timestamp", Text),
    ("toSummonerName", Text),
    ("invitationType", Text),
]));
const ACTION: Shape = Object(&[
    ("id", I64),
    ("actorCellId", I64),
    ("championId", I32),
    ("type", Text),
    ("completed", Flag),
    ("isAllyAction", Flag),
    ("isInProgress", Flag),
    ("pickTurn", I32),
    ("duration", I64),
]);
const SELECTION: Shape = Object(&[("selectedSkinId", I32), ("spell1Id", U64), ("spell2Id", U64)]);
const PAGE: Shape = Object(&[
    ("id", I32),
    ("name", Text),
    ("current", Flag),
    ("order", I32),
    ("primaryStyleId", I32),
    ("subStyleId", I32),
    ("selectedPerkIds", List(&I32)),
    ("isEditable", Flag),
    ("isTemporary", Flag),
]);
const PURCHASE: Shape = Object(&[(
    "items",
    List(&Object(&[
        ("itemKey", Object(&[("itemId", I32), ("inventoryType", Text), ("subInventoryType", Text)])),
        ("quantity", I32),
        ("source", Text),
        (
            "purchaseCurrencyInfo",
            Object(&[("currencyType", Text), ("price", I32), ("originalPrice", I32), ("purchasable", Flag)]),
        ),
    ])),
)]);
const GROUPS: Shape = Object(&[("rewardGroups", List(&Text))]);
const GRANT: Shape = Object(&[("grantId", Text), ("rewardGroupId", Text), ("selections", List(&Text))]);
const BOT: Shape = Object(&[("botDifficulty", Text), ("championId", I32), ("teamId", Text)]);
const HONOR: Shape = Object(&[("gameId", U64), ("honorCategory", Text), ("summonerId", U64), ("puuid", Text)]);
const FRIEND_REQUEST: Shape = Object(&[("gameName", Text), ("tagLine", Text), ("puuid", Text), ("summonerId", U64)]);
const EOG_REPORT: Shape = Object(&[
    ("gameId", U64),
    ("offenderSummonerId", U64),
    ("offenderPuuid", Text),
    ("categories", List(&Text)),
    ("comment", Text),
]);
const REPLAY_CTX: Shape = Object(&[("componentType", Text)]);
const VOICE_MUTE: Shape = Object(&[("isMuted", Flag), ("isTransmitMuted", Flag)]);
const LOADOUT_SLOT: Shape = Object(&[("itemId", I32), ("inventoryType", Text), ("contentId", Text)]);
const TFT_LOADOUT: Shape = Object(&[
    ("id", Text),
    ("name", Text),
    (
        "loadout",
        Object(&[("COMPANION_SLOT", LOADOUT_SLOT), ("TFT_MAP_SKIN_SLOT", LOADOUT_SLOT), ("TFT_DAMAGE_SKIN_SLOT", LOADOUT_SLOT)]),
    ),
]);

fn expected(method: &str, path: &str) -> Option<Shape> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    Some(match (method, &parts[..]) {
        ("POST", ["lol-chat", "v1", "conversations", _, "messages"]) => CHAT,
        ("POST", ["lol-chat", "v1", "friend-requests"]) => FRIEND_REQUEST,
        ("POST", ["lol-honor-v2", "v1", "honor-player"]) => HONOR,
        ("POST", ["lol-player-report-sender", "v1", "end-of-game-reports"]) => EOG_REPORT,
        ("POST", ["lol-replays", "v1", "rofls", _, "download" | "watch"]) => REPLAY_CTX,
        ("PUT", ["lol-voice", "v1", "sessions", _]) | ("PUT", ["lol-voice", "v1", "settings"]) => VOICE_MUTE,
        ("POST", ["lol-lobby", "v2", "lobby"]) => LOBBY,
        ("POST", ["lol-lobby", "v1", "lobby", "custom", "bots"]) => BOT,
        ("PUT", ["lol-lobby", "v2", "lobby", "members", "localMember", "position-preferences"]) => POSITIONS,
        ("POST", ["lol-lobby", "v2", "lobby", "invitations"]) => INVITES,
        ("PATCH", ["lol-champ-select", "v1", "session", "actions", _]) => ACTION,
        ("PATCH", ["lol-champ-select", "v1", "session", "my-selection"]) => SELECTION,
        ("PUT", ["lol-perks", "v1", "currentpage"]) => I32,
        ("POST", ["lol-perks", "v1", "pages"]) | ("PUT", ["lol-perks", "v1", "pages", _]) => PAGE,
        ("POST", ["lol-loot", "v1", "recipes", _, "craft"]) => List(&Text),
        ("POST", ["lol-purchase-widget", "v2", "purchaseItems"]) => PURCHASE,
        ("PUT", ["lol-missions", "v1", "player", _]) => GROUPS,
        ("POST", ["lol-rewards", "v1", "grants", _, "select"]) => GRANT,
        ("PUT", ["lol-loadouts", "v4", "loadouts", _]) => TFT_LOADOUT,
        ("PUT", ["lol-cosmetics", "v1", "selection", "companion" | "tft-map-skin" | "tft-damage-skin"]) => I32,
        ("POST", ["lol-login", "v1", "session", "invoke"]) => Any,
        _ => return None,
    })
}

/// 请求体不对时返回拒绝的答复。
pub fn refuse(method: &str, path: &str, body: &Value) -> Option<Value> {
    let why = match expected(method, path) {
        Some(shape) => check(&shape, body, "body").err()?,
        None if body.is_null() => return None,
        // 新加的写操作必须先在上面登记类型
        None => format!("No schema registered for {method} {path}"),
    };
    Some(json!({ "errorCode": "BAD_REQUEST", "httpStatus": 400, "message": why }))
}

fn check(shape: &Shape, value: &Value, name: &str) -> Result<(), String> {
    let whole = |min: i128, max: i128| {
        value.as_i64().map(i128::from).or(value.as_u64().map(i128::from)).is_some_and(|n| (min..=max).contains(&n))
    };
    let (fits, want) = match shape {
        Any => (true, ""),
        Text => (value.is_string(), "a string"),
        OptionText => (value.is_string() || value.is_null(), "a string or null"),
        Flag => (value.is_boolean(), "a boolean"),
        I32 => (whole(i32::MIN.into(), i32::MAX.into()), "an int32"),
        I64 => (whole(i64::MIN.into(), i64::MAX.into()), "an int64"),
        U64 => (whole(0, u64::MAX.into()), "a uint64"),
        List(inner) => match value.as_array() {
            Some(list) => return list.iter().try_for_each(|v| check(inner, v, name)),
            None => (false, "an array"),
        },
        Object(fields) => match value.as_object() {
            Some(map) => {
                return fields.iter().filter_map(|(k, s)| Some((k, s, map.get(*k)?))).try_for_each(|(k, s, v)| check(s, v, k));
            }
            None => (false, "an object"),
        },
    };
    // 句式照用户念出来的那句仿写，原文没有拿到
    if fits { Ok(()) } else { Err(format!("Could not assign value to '{name}' because the input is not {want}.")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(method: &str, path: &str, body: Value) -> Option<String> {
        refuse(method, path, &body).map(|v| v["message"].as_str().unwrap().to_string())
    }

    #[test]
    fn chat_sender_must_be_text() {
        let path = "/lol-chat/v1/conversations/a@b/messages";
        let not_text = Some("Could not assign value to 'fromId' because the input is not a string.".to_string());
        assert_eq!(why("POST", path, json!({ "body": "hi", "fromId": 7 })), not_text);
        assert_eq!(why("POST", path, json!({ "body": "hi", "fromId": null })), not_text);
        assert_eq!(why("POST", path, json!({ "body": "hi", "type": "chat" })), None);
    }

    #[test]
    fn nested_fields_and_ranges_are_checked() {
        let buy = |price: Value| json!({ "items": [{ "itemKey": { "itemId": 1 }, "purchaseCurrencyInfo": { "price": price } }] });
        let path = "/lol-purchase-widget/v2/purchaseItems";
        assert_eq!(why("POST", path, buy(json!(450))), None);
        assert!(why("POST", path, buy(json!("450"))).unwrap().contains("'price'"));
        assert!(why("POST", path, buy(json!(1.5))).unwrap().contains("'price'"));
        assert!(why("PATCH", "/lol-champ-select/v1/session/my-selection", json!({ "spell1Id": -1 })).is_some());
        assert!(why("POST", "/lol-rewards/v1/grants/g/select", json!({ "rewardGroupId": null })).is_some());
        assert!(why("POST", "/lol-lobby/v2/lobby/invitations", json!([{ "toSummonerId": "7" }])).is_some());
        assert!(why("POST", "/lol-loot/v1/recipes/x/craft", Value::Null).is_some());
        assert!(why("POST", "/brand/new", json!({})).is_some(), "没登记类型的写操作不能放过");
        assert!(why("POST", "/brand/new", Value::Null).is_none());
    }
}
