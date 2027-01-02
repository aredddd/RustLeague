//! 把选人数据变成可以写进日志的样子：只有字段名、类型、数量和几个已知安全的取值，没有任何人的信息。

use std::collections::BTreeSet;

use flow::{Form, Model};
use serde_json::Value;

/// 列出出现过的字段路径和类型，例如 `myTeam[].cellId:数`。数组只看元素，不看个数。
pub fn fields(value: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk(value, "", &mut out);
    out
}

fn walk(value: &Value, path: &str, out: &mut BTreeSet<String>) {
    let kind = match value {
        Value::Object(map) => {
            for (key, inner) in map {
                // 个别接口拿编号当键名，编号可能对应到人
                let long = key.len() > 40 || key.chars().filter(char::is_ascii_digit).count() >= 6;
                let key = if long { "*" } else { key };
                walk(inner, &if path.is_empty() { key.to_string() } else { format!("{path}.{key}") }, out);
            }
            return;
        }
        Value::Array(list) if !list.is_empty() => {
            list.iter().for_each(|v| walk(v, &format!("{path}[]"), out));
            return;
        }
        Value::Array(_) => "空表",
        Value::Null => "空",
        Value::Bool(_) => "真假",
        Value::Number(_) => "数",
        Value::String(_) => "字",
    };
    out.insert(format!("{path}:{kind}"));
}

/// 枚举一类的短词可以原样记；别的只记“其他”。
pub fn word(value: &str) -> &str {
    let plain = !value.is_empty() && value.len() <= 32 && value.chars().all(|c| c.is_ascii_alphabetic() || c == '_' || c == '-');
    if plain { value } else { "其他" }
}

/// 请求体里的所有文字。类型一类的固定词除外。
pub fn texts(body: &Value) -> Vec<String> {
    match body {
        Value::String(s) => vec![s.clone()],
        Value::Array(list) => list.iter().flat_map(texts).collect(),
        Value::Object(map) => map.iter().filter(|(k, _)| *k != "type").flat_map(|(_, v)| texts(v)).collect(),
        _ => vec![],
    }
}

/// 后台的拒绝原文，抹掉可能涉及人的部分：请求里带的文字、非英文、账号和长编号，都换成 *。
pub fn complaint(message: &str, said: &[String]) -> String {
    let inner = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '@' | '%' | '#');
    let secret: BTreeSet<String> =
        said.iter().flat_map(|s| s.split(|c| !inner(c))).filter(|w| !w.is_empty()).map(|w| w.to_ascii_lowercase()).collect();
    let mut out = String::new();
    // 太长的会被截断，最后半个词可能对不上，直接丢掉
    let whole = if message.chars().count() < lcu::REASON_MAX { message } else { message.trim_end_matches(inner) };
    for part in whole.split_inclusive(|c| !inner(c)) {
        let word = part.trim_end_matches(|c| !inner(c));
        let person = !word.is_ascii()
            || word.contains(['@', '%', '#'])
            || word.chars().filter(char::is_ascii_digit).count() >= 4
            || secret.contains(&word.to_ascii_lowercase());
        out.push_str(if person && !word.is_empty() { "*" } else { word });
        out.extend(part[word.len()..].chars().map(|c| if c.is_control() || !c.is_ascii() { ' ' } else { c }));
    }
    out
}

/// 英雄清单里有几个真英雄。-1 是“空禁”，不算。
pub fn roster(data: Option<&Value>) -> String {
    match data.and_then(Value::as_array) {
        None => "没有".into(),
        Some(list) => {
            let real = list.iter().filter_map(Value::as_i64).filter(|&id| id > 0).count();
            format!("{real} 个英雄，共 {} 项{}", list.len(), if list.iter().any(|v| v == -1) { "，含空禁" } else { "" })
        }
    }
}

/// 请求里可以原样记的部分：禁用/选择的英雄编号和是否锁定，以及建房的目标队列编号与模式（绝不记录房间名、密码或聊天内容）。
pub fn choice(path: &str, body: Option<&Value>) -> String {
    let Some(body) = body else { return String::new() };
    if path.starts_with("/lol-champ-select/v1/session/actions/") {
        let kind = body["type"].as_str().map_or("", word);
        return format!(" 英雄 {} 锁定 {} {kind}", body["championId"], body["completed"].as_bool().unwrap_or(false));
    }
    if path == "/lol-lobby/v2/lobby" {
        let qid = body["queueId"].as_i64();
        let mode = body["customGameLobby"]["configuration"]["gameMode"].as_str().map(word);
        let custom = body["customGameLobby"].is_object() || body["isCustom"].as_bool().unwrap_or(false);
        return match (qid, custom, mode) {
            (Some(id), true, Some(m)) => format!(" 队列 {id} 自定义 {m}"),
            (None, true, Some(m)) => format!(" 自定义 {m}"),
            (Some(id), _, _) => format!(" 队列 {id}"),
            _ => String::new(),
        };
    }
    String::new()
}

/// 当前选人情况的一句话，有变化才写日志。
pub fn brief(model: &Model) -> Option<String> {
    let (s, board) = (model.session.as_ref()?, model.board.as_ref()?);
    let form = match board.form {
        Form::Grid => "全部英雄",
        Form::Cards => "卡片",
        Form::Bench => "备战席",
    };
    let mine: Vec<String> = s
        .actions
        .iter()
        .flatten()
        .filter(|a| a.actor_cell_id == s.local_player_cell_id)
        .map(|a| {
            let state = if a.completed {
                "已完成"
            } else if a.is_in_progress {
                "进行中"
            } else {
                "未到"
            };
            format!("{}{state}({})", word(&a.kind), a.champion_id)
        })
        .collect();
    let config = model.lobby.as_ref().map(|l| &l.game_config);
    Some(format!(
        "选人：队列 {} 房间队列 {} 模式 {} 自定义 {} 阶段 {}/{:?} 形态 {form} 我的动作 [{}] 已有英雄 {} 卡片 {} 备战席 {}({}) 重随 {}({}) 可选英雄 {} 可禁用 {}{} 分路数据 {} 队友 {} 对手 {}",
        s.queue_id,
        config.map_or(0, |c| c.queue_id),
        word(model.game_mode()),
        s.is_custom_game,
        word(&s.timer.phase),
        board.stage,
        mine.join(" "),
        board.me().is_some_and(|m| m.champion > 0),
        model.cards.len(),
        s.bench_champions.len(),
        s.bench_enabled,
        s.rerolls_remaining,
        s.allow_rerolling,
        model.pickable.len(),
        model.bannable.len(),
        if model.guessing_bans() { "（没给，用全部英雄顶替）" } else { "" },
        model.lanes.len(),
        s.my_team.len(),
        s.their_team.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_structure_and_drops_values() {
        let text = fields(&json!({
            "myTeam": [{ "gameName": "张三", "puuid": "abc-secret", "summonerId": 4007123456i64 }, { "wardSkinId": 1 }],
            "benchChampions": [], "timer": { "phase": "PLANNING" }, "4007123456": true
        }))
        .into_iter()
        .collect::<Vec<_>>()
        .join(" ");
        assert_eq!(
            text,
            "*:真假 benchChampions:空表 myTeam[].gameName:字 myTeam[].puuid:字 myTeam[].summonerId:数 myTeam[].wardSkinId:数 timer.phase:字"
        );
    }

    #[test]
    fn complaints_keep_the_field_but_not_the_person() {
        let why = "Could not assign value to 'fromId' because the input is not a string.";
        let said = texts(&json!({ "body": "gg 你好 Nice", "type": "chat" }));
        assert_eq!(complaint(why, &said), why);
        assert_eq!(
            complaint("lol-chat: \"gg 你好 nice\" from 张三#123 to ab-1@hn10.pvp.net id 4007123456, code 400\n", &said),
            "lol-chat: \"* * *\" from * to *.pvp.net id *, code 400 "
        );
        let long = format!("{} secre", "x ".repeat(197));
        assert_eq!(long.len(), lcu::REASON_MAX);
        assert!(!complaint(&long, &["secret".into()]).contains("secre"));
    }

    #[test]
    fn rosters_and_choices_show_numbers_only() {
        assert_eq!(roster(Some(&json!([-1]))), "0 个英雄，共 1 项，含空禁");
        assert_eq!(roster(Some(&json!([1, 2]))), "2 个英雄，共 2 项");
        assert_eq!(roster(None), "没有");
        let action = "/lol-champ-select/v1/session/actions/3";
        let body = json!({ "championId": 122, "completed": true, "type": "ban", "note": "张三" });
        assert_eq!(choice(action, Some(&body)), " 英雄 122 锁定 true ban");
        assert_eq!(choice("/lol-lobby/v2/lobby", Some(&json!({ "queueId": 1100 }))), " 队列 1100");
        assert_eq!(
            choice(
                "/lol-lobby/v2/lobby",
                Some(&json!({
                    "queueId": 3140,
                    "customGameLobby": {
                        "lobbyName": "张三的训练",
                        "lobbyPassword": "1234",
                        "configuration": { "gameMode": "PRACTICETOOL" }
                    }
                }))
            ),
            " 队列 3140 自定义 PRACTICETOOL"
        );
        assert_eq!(choice("/lol-chat/v1/conversations/x/messages", Some(&json!({ "body": "你好" }))), "");
    }

    #[test]
    fn free_text_is_not_a_word() {
        assert_eq!(word("BAN_PICK"), "BAN_PICK");
        assert_eq!(word("augment-pick"), "augment-pick");
        assert_eq!((word("张三"), word("abc#123"), word("")), ("其他", "其他", "其他"));
    }
}
