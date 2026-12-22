//! 只声明界面用得到的字段。字段名以 LeagueAkari（国服可用）为准，
//! 再用 KebsCS 2026-10 的接口文档补齐换楼层等新接口。未知字段自动忽略，缺失字段用默认值。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

macro_rules! lcu_types {
    ($($(#[$meta:meta])* $name:ident { $($(#[$fmeta:meta])* $field:ident : $ty:ty),* $(,)? })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($(#[$fmeta])* pub $field: $ty,)* }
    )*};
}

lcu_types! {
    // ---- 召唤师与段位 ----
    Summoner {
        game_name: String,
        tag_line: String,
        display_name: String,
        puuid: String,
        summoner_id: i64,
        summoner_level: i64,
        profile_icon_id: i64,
        percent_complete_for_next_level: i64,
    }
    RankedStats { queues: Vec<RankedEntry> }
    RankedEntry {
        queue_type: String,
        tier: String,
        division: String,
        league_points: i64,
        wins: i64,
        losses: i64,
        is_provisional: bool,
        provisional_games_remaining: i64,
        previous_season_end_tier: String,
        previous_season_end_division: String,
    }
    /// 结算时的胜点变化
    LpChange {
        game_id: i64,
        queue_type: String,
        tier: String,
        division: String,
        league_points: i64,
        league_points_delta: i64,
    }

    // ---- 大厅 ----
    Lobby {
        can_start_activity: bool,
        game_config: GameConfig,
        invitations: Vec<LobbyInvitation>,
        local_member: LobbyMember,
        members: Vec<LobbyMember>,
        multi_user_chat_id: String,
        party_id: String,
        party_type: String,
        restrictions: Vec<Restriction>,
        warnings: Vec<Restriction>,
    }
    GameConfig {
        queue_id: i64,
        game_mode: String,
        map_id: i64,
        is_custom: bool,
        max_lobby_size: i64,
        max_team_size: i64,
        show_position_selector: bool,
        custom_lobby_name: String,
        custom_team100: Vec<LobbyMember>,
        custom_team200: Vec<LobbyMember>,
    }
    LobbyMember {
        puuid: String,
        summoner_id: i64,
        summoner_name: String,
        summoner_internal_name: String,
        summoner_level: i64,
        summoner_icon_id: i64,
        is_leader: bool,
        is_bot: bool,
        ready: bool,
        first_position_preference: String,
        second_position_preference: String,
        allowed_invite_others: bool,
        allowed_kick_others: bool,
        allowed_start_activity: bool,
    }
    LobbyInvitation {
        invitation_id: String,
        state: String,
        to_summoner_id: i64,
        to_summoner_name: String,
    }
    Restriction {
        restriction_code: String,
        expired_timestamp: i64,
        summoner_ids: Vec<i64>,
    }
    ReceivedInvitation {
        invitation_id: String,
        from_summoner_id: i64,
        from_summoner_name: String,
        can_accept_invitation: bool,
        state: String,
        game_config: InvitationGameConfig,
    }
    InvitationGameConfig { queue_id: i64, game_mode: String, map_id: i64 }
    Queue {
        id: i64,
        name: String,
        short_name: String,
        description: String,
        category: String,
        game_mode: String,
        map_id: i64,
        is_ranked: bool,
        is_visible: bool,
        is_custom: bool,
        queue_availability: String,
        show_position_selector: bool,
        maximum_participant_list_size: i64,
        game_select_mode_group: String,
        game_select_priority: i64,
    }

    // ---- 匹配 ----
    Search {
        search_state: String,
        is_currently_in_queue: bool,
        estimated_queue_time: f64,
        time_in_queue: f64,
        queue_id: i64,
        errors: Vec<SearchError>,
        low_priority_data: LowPriority,
        ready_check: ReadyCheck,
        dodge_data: DodgeData,
    }
    SearchError {
        id: i64,
        error_type: String,
        message: String,
        penalized_summoner_id: i64,
        penalty_time_remaining: f64,
    }
    LowPriority {
        penalized_summoner_ids: Vec<i64>,
        penalty_time: f64,
        penalty_time_remaining: f64,
        reason: String,
    }
    DodgeData { dodger_id: i64, state: String }
    ReadyCheck {
        state: String,
        player_response: String,
        timer: f64,
        dodge_warning: String,
        decliner_ids: Vec<i64>,
    }

    // ---- 选人 ----
    ChampSelectSession {
        id: String,
        game_id: i64,
        queue_id: i64,
        actions: Vec<Vec<Action>>,
        bans: Bans,
        bench_champions: Vec<BenchChampion>,
        bench_enabled: bool,
        chat_details: ChatDetails,
        is_custom_game: bool,
        is_spectating: bool,
        local_player_cell_id: i64,
        my_team: Vec<TeamMember>,
        their_team: Vec<TeamMember>,
        pick_order_swaps: Vec<SwapContract>,
        position_swaps: Vec<SwapContract>,
        trades: Vec<SwapContract>,
        timer: Timer,
        allow_rerolling: bool,
        rerolls_remaining: i64,
        allow_skin_selection: bool,
        counter: i64,
    }
    Action {
        id: i64,
        actor_cell_id: i64,
        champion_id: i64,
        completed: bool,
        is_ally_action: bool,
        is_in_progress: bool,
        pick_turn: i64,
        #[serde(rename = "type")]
        kind: String,
    }
    Bans { my_team_bans: Vec<i64>, their_team_bans: Vec<i64>, num_bans: i64 }
    BenchChampion { champion_id: i64, is_priority: bool }
    ChatDetails { multi_user_chat_id: String }
    TeamMember {
        cell_id: i64,
        assigned_position: String,
        champion_id: i64,
        champion_pick_intent: i64,
        game_name: String,
        tag_line: String,
        player_alias: String,
        name_visibility_type: String,
        puuid: String,
        summoner_id: i64,
        selected_skin_id: i64,
        spell1_id: i64,
        spell2_id: i64,
        team: i64,
        is_autofilled: bool,
    }
    SwapContract { id: i64, cell_id: i64, state: String }
    Timer {
        phase: String,
        adjusted_time_left_in_phase: f64,
        internal_now_in_epoch_ms: f64,
        total_time_in_phase: f64,
        is_infinite: bool,
    }
    CarouselSkin {
        id: i64,
        champion_id: i64,
        name: String,
        is_base: bool,
        unlocked: bool,
        disabled: bool,
        splash_path: String,
        tile_path: String,
        child_skins: Vec<ChildSkin>,
    }
    ChildSkin { id: i64, name: String, unlocked: bool, disabled: bool, colors: Vec<String>, chroma_preview_path: String }

    // ---- 符文 ----
    PerkPage {
        id: i64,
        name: String,
        current: bool,
        is_editable: bool,
        is_deletable: bool,
        is_valid: bool,
        is_temporary: bool,
        primary_style_id: i64,
        sub_style_id: i64,
        selected_perk_ids: Vec<i64>,
        order: i64,
    }
    PerkInventory { can_add_custom_page: bool, owned_page_count: i64, custom_page_count: i64 }
    PerkStyles { styles: Vec<PerkStyle> }
    PerkStyle {
        id: i64,
        name: String,
        icon_path: String,
        allowed_sub_styles: Vec<i64>,
        slots: Vec<PerkSlot>,
        default_perks: Vec<i64>,
        default_sub_style: i64,
    }
    PerkSlot {
        /// kKeyStone / kMixedRegularSplashable / kStatMod
        #[serde(rename = "type")]
        kind: String,
        slot_label: String,
        perks: Vec<i64>,
    }
    Perk { id: i64, name: String, icon_path: String, short_desc: String }

    // ---- 聊天 ----
    Friend {
        id: String,
        pid: String,
        puuid: String,
        summoner_id: i64,
        game_name: String,
        game_tag: String,
        name: String,
        note: String,
        icon: i64,
        availability: String,
        status_message: String,
        group_id: i64,
        group_name: String,
        product: String,
        /// 除了字符串还可能混入别的类型，按需取。
        lol: HashMap<String, Value>,
    }
    ChatMe { availability: String, game_name: String, status_message: String, id: String, pid: String, summoner_id: i64 }
    Conversation {
        id: String,
        #[serde(rename = "type")]
        kind: String,
        name: String,
        game_name: String,
        pid: String,
        unread_message_count: i64,
        last_message: ChatMessage,
    }
    ChatMessage {
        id: String,
        body: String,
        from_id: String,
        from_pid: String,
        from_summoner_id: i64,
        timestamp: String,
        #[serde(rename = "type")]
        kind: String,
    }

    // ---- 战绩 ----
    MatchHistory { games: MatchGames }
    MatchGames { game_count: i64, games: Vec<Game> }
    Game {
        game_id: i64,
        game_creation: i64,
        game_duration: i64,
        game_mode: String,
        queue_id: i64,
        map_id: i64,
        end_of_game_result: String,
        participants: Vec<Participant>,
        participant_identities: Vec<ParticipantIdentity>,
        teams: Vec<GameTeam>,
    }
    Participant {
        participant_id: i64,
        champion_id: i64,
        spell1_id: i64,
        spell2_id: i64,
        team_id: i64,
        stats: ParticipantStats,
        timeline: ParticipantTimeline,
    }
    ParticipantTimeline { lane: String, role: String }
    ParticipantStats {
        win: bool,
        kills: i64,
        deaths: i64,
        assists: i64,
        champ_level: i64,
        gold_earned: i64,
        total_minions_killed: i64,
        neutral_minions_killed: i64,
        total_damage_dealt_to_champions: i64,
        total_damage_taken: i64,
        vision_score: i64,
        largest_multi_kill: i64,
        game_ended_in_early_surrender: bool,
        team_early_surrendered: bool,
        item0: i64, item1: i64, item2: i64, item3: i64, item4: i64, item5: i64, item6: i64,
        perk0: i64,
        perk_primary_style: i64,
        perk_sub_style: i64,
    }
    ParticipantIdentity { participant_id: i64, player: MatchPlayer }
    MatchPlayer { game_name: String, tag_line: String, summoner_name: String, puuid: String, summoner_id: i64, profile_icon: i64 }
    GameTeam {
        team_id: i64,
        /// 国服返回 "Win" / "Fail"
        win: String,
        tower_kills: i64,
        dragon_kills: i64,
        baron_kills: i64,
        bans: Vec<TeamBan>,
    }
    TeamBan { champion_id: i64, pick_turn: i64 }

    // ---- 结算 ----
    EndOfGame {
        game_id: i64,
        game_length: i64,
        game_mode: String,
        queue_type: String,
        ranked: bool,
        game_ended_in_early_surrender: bool,
        multi_user_chat_id: String,
        local_player: EogPlayer,
        teams: Vec<EogTeam>,
    }
    EogTeam { team_id: i64, is_player_team: bool, is_winning_team: bool, players: Vec<EogPlayer> }
    EogPlayer {
        champion_id: i64,
        champion_name: String,
        riot_id_game_name: String,
        riot_id_tag_line: String,
        summoner_name: String,
        puuid: String,
        summoner_id: i64,
        is_local_player: bool,
        leaver: bool,
        items: Vec<i64>,
        spell1_id: i64,
        spell2_id: i64,
        level: i64,
        /// 大写下划线的键，例如 CHAMPIONS_KILLED
        stats: HashMap<String, Value>,
    }

    /// 结算前的一步（通常是点赞），`name` 为空表示没有
    PreEndOfGameStep { name: String, priority: i64 }

    // ---- 静态数据 ----
    Champion { id: i64, name: String, alias: String, description: String, square_portrait_path: String, roles: Vec<String> }
    SummonerSpell { id: i64, name: String, description: String, icon_path: String, cooldown: f64, summoner_level: i64, game_modes: Vec<String> }
    Item { id: i64, name: String, icon_path: String }
}

impl ParticipantStats {
    pub fn items(&self) -> [i64; 7] {
        [self.item0, self.item1, self.item2, self.item3, self.item4, self.item5, self.item6]
    }

    pub fn cs(&self) -> i64 {
        self.total_minions_killed + self.neutral_minions_killed
    }
}

impl EogPlayer {
    pub fn stat(&self, key: &str) -> i64 {
        self.stats.get(key).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))).unwrap_or(0)
    }

    pub fn display_name(&self) -> &str {
        if self.riot_id_game_name.is_empty() { &self.summoner_name } else { &self.riot_id_game_name }
    }
}

impl MatchPlayer {
    pub fn display_name(&self) -> &str {
        if self.game_name.is_empty() { &self.summoner_name } else { &self.game_name }
    }
}

impl Friend {
    pub fn display_name(&self) -> &str {
        if self.game_name.is_empty() { &self.name } else { &self.game_name }
    }

    pub fn lol(&self, key: &str) -> &str {
        self.lol.get(key).and_then(Value::as_str).unwrap_or("")
    }
}

impl Summoner {
    pub fn name(&self) -> &str {
        if self.game_name.is_empty() { &self.display_name } else { &self.game_name }
    }
}
