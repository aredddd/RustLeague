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
            format!("{}{state}", word(&a.kind))
        })
        .collect();
    let config = model.lobby.as_ref().map(|l| &l.game_config);
    Some(format!(
        "选人：队列 {} 房间队列 {} 模式 {} 自定义 {} 阶段 {}/{:?} 形态 {form} 我的动作 [{}] 已有英雄 {} 卡片 {} 备战席 {}({}) 重随 {}({}) 可选英雄 {} 队友 {} 对手 {}",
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
    fn free_text_is_not_a_word() {
        assert_eq!(word("BAN_PICK"), "BAN_PICK");
        assert_eq!(word("augment-pick"), "augment-pick");
        assert_eq!((word("张三"), word("abc#123"), word("")), ("其他", "其他", "其他"));
    }
}
