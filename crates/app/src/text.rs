//! 面向用户的中文文案与格式化。

use insights::Lane;

/// 客户端位置代号的中文名。五条分路的叫法只写在 [`Lane::label`]；“补位”只来自排队时的选择。
pub fn position(p: &str) -> &'static str {
    match Lane::parse(p) {
        Some(lane) => lane.label(),
        None if p.eq_ignore_ascii_case("FILL") => "补位",
        None => "",
    }
}

pub fn tier(t: &str) -> &'static str {
    match t {
        "IRON" => "坚韧黑铁",
        "BRONZE" => "英勇黄铜",
        "SILVER" => "不屈白银",
        "GOLD" => "荣耀黄金",
        "PLATINUM" => "华贵铂金",
        "EMERALD" => "流光翡翠",
        "DIAMOND" => "璀璨钻石",
        "MASTER" => "超凡大师",
        "GRANDMASTER" => "傲世宗师",
        "CHALLENGER" => "最强王者",
        _ => "未定级",
    }
}

pub fn rank(t: &str, division: &str) -> String {
    let apex = matches!(t, "MASTER" | "GRANDMASTER" | "CHALLENGER");
    match division {
        "" | "NA" => tier(t).into(),
        _ if apex => tier(t).into(),
        d => format!("{} {d}", tier(t)),
    }
}

/// 千分位。
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::from(if n < 0 { "−" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn clock(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

pub fn ago(then_ms: i64, now_ms: i64) -> String {
    let minutes = (now_ms - then_ms).max(0) / 60_000;
    match minutes {
        0 => "刚刚".into(),
        1..60 => format!("{minutes} 分钟前"),
        60..1440 => format!("{} 小时前", minutes / 60),
        _ => format!("{} 天前", minutes / 1440),
    }
}

pub fn queue(id: i64) -> &'static str {
    match id {
        0 => "自定义",
        400 | 430 => "匹配",
        420 => "单双排",
        440 => "灵活排位",
        450 => "大乱斗",
        480 | 490 => "快速",
        900 | 1900 => "无限火力",
        1090 => "云顶之弈",
        1100 => "云顶排位",
        1130 => "狂暴模式",
        1160 => "云顶双人",
        1220 => "发条鸟试炼",
        1700 | 1750 => "斗魂竞技场",
        2300 => "神木之门",
        2400 => "海克斯大乱斗",
        _ => "其他模式",
    }
}

/// 排位队列对应的段位类型。
pub fn rank_queue(queue_id: i64) -> &'static str {
    match queue_id {
        420 => "RANKED_SOLO_5x5",
        440 => "RANKED_FLEX_SR",
        1100 => "RANKED_TFT",
        1130 => "RANKED_TFT_TURBO",
        1160 => "RANKED_TFT_DOUBLE_UP",
        _ => "",
    }
}

/// 胜率，参数是 0 到 1。
pub fn percent(rate: f64) -> String {
    format!("{:.1}%", rate * 100.)
}

/// 场次。上万的写成万，窄处也放得下。
pub fn games(n: u64) -> String {
    match n {
        0..10_000 => format!("{n} 场"),
        10_000..1_000_000 => format!("{:.1} 万场", n as f64 / 10_000.),
        _ => format!("{} 万场", n / 10_000),
    }
}

pub fn role(r: &str) -> &'static str {
    match r {
        "tank" => "坦克",
        "fighter" => "战士",
        "assassin" => "刺客",
        "mage" => "法师",
        "marksman" => "射手",
        "support" => "辅助",
        _ => "",
    }
}

/// 好友正在进行的对局模式短名（用于好友列表「模式 · 时长」，不展示英雄名）。
pub fn friend_game_mode(queue_type: &str, queue_id: i64) -> &'static str {
    let upper = queue_type.to_ascii_uppercase();
    match upper.as_str() {
        "RANKED_SOLO_5X5" => "单双排",
        "RANKED_FLEX_SR" => "灵活排位",
        "NORMAL" | "NORMAL_DRAFT" | "NORMAL_BLIND" => "匹配",
        "SWIFTPLAY" | "QUICKPLAY" => "快速",
        "ARAM" | "ARAM_UNRANKED_5X5" => "大乱斗",
        "KIWI" => "海克斯大乱斗",
        "CHERRY" | "ARENA" => "斗魂竞技场",
        "URF" | "ARURF" => "无限火力",
        "RANKED_TFT" => "云顶排位",
        "RANKED_TFT_TURBO" => "狂暴模式",
        "RANKED_TFT_DOUBLE_UP" => "云顶双人",
        "NORMAL_TFT" | "TFT" => "云顶之弈",
        "PRACTICETOOL" => "训练模式",
        "CUSTOM" => "自定义",
        "BOT" | "INTRO" | "BEGINNER" | "INTERMEDIATE" => "人机",
        _ if upper.contains("TFT") && upper.contains("DOUBLE") => "云顶双人",
        _ if upper.contains("TFT") && upper.contains("RANKED") => "云顶排位",
        _ if upper.contains("TFT") => "云顶之弈",
        _ if upper.contains("RANKED") => "排位",
        _ if upper.contains("ARAM") => "大乱斗",
        _ if queue_id > 0 => match queue(queue_id) {
            "其他模式" => "游戏中",
            known => known,
        },
        _ => "游戏中",
    }
}

/// 好友当前在做什么：(说明, 是否空闲可邀请)
pub fn presence(availability: &str, game: &str) -> (&'static str, bool) {
    match (availability, game) {
        ("offline", _) => ("离线", false),
        ("mobile", _) => ("手机在线", false),
        (_, "inGame" | "inProgress") => ("游戏中", false),
        (_, "championSelect") => ("选人中", false),
        (_, "inQueue") => ("排队中", false),
        (_, g) if g.starts_with("hosting") => ("组队中", true),
        ("away", _) => ("离开", true),
        ("dnd", _) => ("忙碌", true),
        _ => ("在线", true),
    }
}

/// 好友当前对局已进行的时长（分钟），避免每秒高频重绘。
pub fn elapsed_minutes(started_ms: i64, now_ms: i64) -> Option<String> {
    let diff = now_ms - started_ms;
    // 超过 6 小时通常是客户端遗留的旧时间戳，忽略
    if !(0..=6 * 3_600_000).contains(&diff) {
        return None;
    }
    let minutes = diff / 60_000;
    Some(if minutes == 0 { "<1 分钟".into() } else { format!("{minutes} 分钟") })
}

pub fn restriction(code: &str) -> &'static str {
    match code {
        "PlayerDodgeRestriction" | "PlayerReadyCheckFailRestriction" => "多次退出选人或未接受对局",
        "PlayerLeaverBustedRestriction" | "PlayerLeaverQueueLockoutRestriction" => "逃跑惩罚",
        "PlayerRankedSuspensionRestriction" => "排位资格被暂停",
        "PlayerBannedRestriction" => "账号被限制",
        "PlayerMinorRestriction" | "PlayerTimePlayedRestriction" | "PlayerBingeRestriction" => "防沉迷限制",
        "PlayerLevelRestriction" | "PlayerMinLevelRestriction" => "等级不够",
        "PlayerAvailableChampionRestriction" => "可用英雄数量不够",
        "TeamDivisionRestriction" | "TeamSkillRestriction" => "队友之间段位差距过大",
        "TeamMaxSizeRestriction" | "TeamMinSizeRestriction" | "TeamSizeRestriction" => "队伍人数不符合",
        "QueueDisabled" | "QueueUnsupported" => "该模式暂未开放",
        _ => "暂时不能排队",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(-900), "−900");
        assert_eq!(clock(65), "1:05");
        assert_eq!(clock(3_725), "1:02:05");
        assert_eq!(rank("EMERALD", "II"), "流光翡翠 II");
        assert_eq!(rank("MASTER", "I"), "超凡大师");
        assert_eq!(rank("", ""), "未定级");
        assert_eq!(percent(0.5234), "52.3%");
        assert_eq!([games(812), games(12_340), games(2_345_678)], ["812 场", "1.2 万场", "234 万场"]);
        assert_eq!(ago(0, 3 * 3_600_000), "3 小时前");
        assert_eq!(elapsed_minutes(10_000, 35_000).as_deref(), Some("<1 分钟"));
        assert_eq!(elapsed_minutes(0, 14 * 60_000).as_deref(), Some("14 分钟"));
        assert_eq!(elapsed_minutes(0, 9 * 3_600_000), None);
        assert_eq!(rank_queue(1100), "RANKED_TFT");
        assert_eq!(queue(1100), "云顶排位");
        assert_eq!(friend_game_mode("RANKED_SOLO_5x5", 420), "单双排");
        assert_eq!(friend_game_mode("ARAM_UNRANKED_5x5", 450), "大乱斗");
        assert_eq!(friend_game_mode("RANKED_TFT", 1100), "云顶排位");
        assert_eq!(friend_game_mode("", 2400), "海克斯大乱斗");
        assert_eq!(friend_game_mode("", 0), "游戏中");
    }
}

#[cfg(test)]
mod position_tests {
    use super::position;

    #[test]
    fn support_is_never_called_autofill() {
        for (code, name) in [
            ("top", "上单"),
            ("jungle", "打野"),
            ("middle", "中单"),
            ("bottom", "下路"),
            ("utility", "辅助"),
            ("UTILITY", "辅助"),
            ("FILL", "补位"),
            ("fill", "补位"),
            ("UNSELECTED", ""),
            ("", ""),
        ] {
            assert_eq!(position(code), name, "{code}");
        }
    }
}
