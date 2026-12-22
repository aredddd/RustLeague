//! 面向用户的中文文案与格式化。

pub fn position(p: &str) -> &'static str {
    match p.to_ascii_uppercase().as_str() {
        "TOP" => "上路",
        "JUNGLE" => "打野",
        "MIDDLE" => "中路",
        "BOTTOM" => "下路",
        "UTILITY" => "辅助",
        "FILL" => "补位",
        _ => "",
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
        1700 | 1750 => "斗魂竞技场",
        2300 => "神木之门",
        2400 => "海克斯大乱斗",
        _ => "其他模式",
    }
}

/// 一句话说清这个模式怎么玩。
pub fn pitch(id: i64) -> &'static str {
    match id {
        400 | 430 => "召唤师峡谷，不影响段位",
        420 => "召唤师峡谷，最多两人一起",
        440 => "召唤师峡谷，可以五人组队",
        450 => "随机英雄，一条路打到底",
        480 | 490 => "召唤师峡谷，开局更快",
        900 | 1900 => "技能几乎没有冷却",
        1700 | 1750 => "两人一队，多队混战",
        2400 => "大乱斗加海克斯强化",
        _ => "",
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

/// 好友当前在做什么：(说明, 是否空闲可邀请)
pub fn presence(availability: &str, game: &str) -> (&'static str, bool) {
    match (availability, game) {
        ("offline", _) => ("离线", false),
        ("mobile", _) => ("手机在线", false),
        (_, "inGame") => ("游戏中", false),
        (_, "championSelect") => ("选人中", false),
        (_, "inQueue") => ("排队中", false),
        (_, g) if g.starts_with("hosting") => ("组队中", true),
        ("away", _) => ("离开", true),
        ("dnd", _) => ("忙碌", true),
        _ => ("在线", true),
    }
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
        assert_eq!(ago(0, 3 * 3_600_000), "3 小时前");
    }
}
