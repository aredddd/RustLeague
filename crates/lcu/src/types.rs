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
        bot_champion_id: i64,
        bot_difficulty: String,
        bot_id: String,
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
        #[serde(rename = "type")]
        queue_type: String,
        game_mode: String,
        map_id: i64,
        is_ranked: bool,
        is_visible: bool,
        is_custom: bool,
        queue_availability: String,
        show_position_selector: bool,
        maximum_participant_list_size: i64,
        allowable_premade_sizes: Vec<i64>,
        game_select_category: String,
        game_select_mode_group: String,
        game_select_priority: i64,
    }
    CustomGameQueues {
        subcategories: Vec<CustomGameSubcategory>,
        queue_availability: String,
        spectator_policies: Vec<String>,
        game_server_regions: Vec<String>,
    }
    CustomGameSubcategory {
        map_id: i64,
        game_mode: String,
        mutators: Vec<CustomGameMutator>,
        num_players_per_team: i64,
        queue_availability: String,
        custom_spectator_policies: Vec<String>,
    }
    CustomGameMutator {
        id: i64,
        name: String,
        pick_mode: String,
        ban_mode: String,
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
        /// 为真时要从发到手的几张英雄卡片里选（大乱斗、海克斯大乱斗）
        allow_subset_champion_picks: bool,
        allow_rerolling: bool,
        rerolls_remaining: i64,
        skip_champion_select: bool,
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
    SkinOwnership {
        owned: bool,
        loyalty_reward: bool,
        xbox_gp_reward: bool,
        rental: SkinRental,
    }
    SkinRental {
        rented: bool,
    }
    CarouselSkin {
        id: i64,
        champion_id: i64,
        name: String,
        is_base: bool,
        unlocked: bool,
        disabled: bool,
        ownership: SkinOwnership,
        splash_path: String,
        tile_path: String,
        child_skins: Vec<ChildSkin>,
    }
    ChildSkin {
        id: i64,
        name: String,
        short_name: String,
        is_base: bool,
        unlocked: bool,
        disabled: bool,
        ownership: SkinOwnership,
        colors: Vec<String>,
        chroma_preview_path: String,
        splash_path: String,
        tile_path: String,
        stage: i64,
    }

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
    FriendGroup {
        id: i64,
        name: String,
        priority: i64,
        collapsed: bool,
        is_meta_group: bool,
        is_localized: bool,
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
        /// 召唤师账号等级（非局内英雄等级；局内英雄等级在 `stats["LEVEL"]`）
        level: i64,
        /// 大写下划线的键，例如 CHAMPIONS_KILLED
        stats: HashMap<String, Value>,
    }

    /// 结算前的一步（通常是点赞），`name` 为空表示没有
    PreEndOfGameStep { name: String, priority: i64 }
    HonorBallot {
        game_id: i64,
        eligible_allies: Vec<HonorPlayer>,
        eligible_players: Vec<HonorPlayer>,
    }
    HonorPlayer {
        summoner_id: i64,
        puuid: String,
        summoner_name: String,
        champion_id: i64,
        bot_player: bool,
    }
    HonorEogData {
        game_id: i64,
        honors: Vec<HonorReceived>,
        total_honors: i64,
    }
    HonorReceived {
        honor_category: String,
        voter_relationship: String,
        sender_puuid: String,
    }

    // ---- 静态数据 ----
    Champion { id: i64, name: String, alias: String, description: String, square_portrait_path: String, roles: Vec<String> }
    SummonerSpell { id: i64, name: String, description: String, icon_path: String, cooldown: f64, summoner_level: i64, game_modes: Vec<String> }
    Item { id: i64, name: String, icon_path: String }

    // ---- 战利品 ----
    /// 字段名以国服 16.24 实测响应为准
    Loot {
        loot_id: String,
        #[serde(rename = "type")]
        kind: String,
        count: i64,
        display_categories: String,
        item_desc: String,
        localized_name: String,
        localized_description: String,
        item_status: String,
        redeemable_status: String,
        rarity: String,
        value: i64,
        disenchant_value: i64,
        tile_path: String,
        store_item_id: i64,
        upgrade_loot_name: String,
        tags: String,
        is_new: bool,
    }
    LootRecipe {
        recipe_name: String,
        /// OPEN、DISENCHANT、UPGRADE、REROLL、FORGE
        #[serde(rename = "type")]
        kind: String,
        description: String,
        context_menu_text: String,
        slots: Vec<LootSlot>,
        outputs: Vec<LootOutput>,
    }
    LootSlot { slot_number: i64, loot_ids: Vec<String>, quantity: i64 }
    LootOutput { loot_name: String, quantity: i64 }
    LootUpdate { added: Vec<LootDelta>, redeemed: Vec<LootDelta>, removed: Vec<LootDelta> }
    LootDelta { delta_count: i64, player_loot: Loot }

    // ---- 任务、奖励、活动 ----
    Mission {
        id: String,
        title: String,
        description: String,
        helper_text: String,
        status: String,
        mission_type: String,
        series_name: String,
        icon_image_url: String,
        end_time: i64,
        sequence: i64,
        objectives: Vec<Objective>,
        rewards: Vec<MissionReward>,
        reward_strategy: MissionStrategy,
    }
    Objective { description: String, progress: Progress, status: String }
    Progress { current_progress: i64, total_count: i64 }
    MissionReward {
        description: String,
        icon_url: String,
        small_icon_url: String,
        item_id: String,
        quantity: i64,
        reward_group: String,
        reward_type: String,
    }
    MissionStrategy { group_strategy: String, select_max_group_count: i64, select_min_group_count: i64 }
    Grant { info: GrantInfo, reward_group: GrantGroup }
    GrantInfo { id: String, status: String, date_created: String }
    GrantGroup {
        id: String,
        localizations: Localized,
        rewards: Vec<GrantReward>,
        reward_strategy: String,
        selection_strategy_config: GrantLimit,
    }
    GrantLimit { max_selections_allowed: i64, min_selections_allowed: i64 }
    GrantReward { id: String, item_id: String, item_type: String, quantity: i64, localizations: Localized, media: GrantMedia }
    GrantMedia { icon_url: String }
    Localized { title: String, description: String, details: String }
    EventEntry { event_id: String, event_info: EventInfo }
    EventInfo {
        event_name: String,
        event_type: String,
        event_icon: String,
        end_date: String,
        progress_end_date: String,
        is_pass_purchased: bool,
        unclaimed_reward_count: i64,
        current_token_balance: i64,
        event_token_image: String,
    }
    TrackItem { threshold: String, state: String, progress_required: i64, reward_options: Vec<TrackReward> }
    TrackReward {
        reward_name: String,
        reward_description: String,
        reward_group_id: String,
        thumb_icon_path: String,
        header_type: String,
        /// Selected 已领、Unselected 可领、Unlocked 等级没到、Locked 要通行证
        state: String,
    }
    TrackXp { current_level: i64, #[serde(rename = "currentLevelXP")] current_level_xp: i64, #[serde(rename = "totalLevelXP")] total_level_xp: i64, is_bonus_phase: bool }

    // ---- 商城 ----
    /// 由 [`crate::slim`] 从整份目录里挑出来的字段
    CatalogItem {
        inventory_type: String,
        sub_inventory_type: String,
        item_id: i64,
        name: String,
        prices: Vec<CatalogPrice>,
        sale: CatalogSale,
        item_requirements: Vec<CatalogKey>,
        release_date: Value,
    }
    CatalogPrice { currency: String, cost: i64 }
    CatalogSale { start_date: Value, end_date: Value, prices: Vec<CatalogPrice> }
    CatalogKey { inventory_type: String, item_id: i64 }
    InventoryItem { item_id: i64, inventory_type: String, owned: bool, ownership_type: String }
    Purchasable {
        item: PurchasableItem,
        purchase_options: Vec<PurchaseOption>,
        validation_errors: Vec<ValidationError>,
    }
    PurchasableItem { item_id: i64, inventory_type: String, name: String, owned: bool }
    PurchaseOption { price_details: Vec<PriceDetail> }
    PriceDetail { price: PurchasePrice }
    PurchasePrice { currency_type: String, price: i64, original_price: i64, purchasable: bool }
    ValidationError { id: String }

    /// 图标与名称索引的一条，见 [`crate::slim`]
    ArtEntry { key: String, name: String, image: String, splash: String }

    /// 云顶之弈装扮（小小英雄 / 棋盘 / 进攻特效），由 [`crate::slim`] 从静态清单精简得到
    TftCosmetic {
        item_id: i64,
        content_id: String,
        name: String,
        loadouts_icon: String,
        level: i64,
        group_name: String,
    }

    // ---- 回放与队内语音 ----
    ReplayMetadata {
        game_id: i64,
        state: String,
        download_progress: i32,
    }
    VoiceSession {
        id: String,
        status: String,
        is_muted: bool,
        is_transmit_muted: bool,
        volume: i32,
        participants: Vec<Value>,
    }
    VoiceSettings {
        is_muted: bool,
        is_transmit_muted: bool,
    }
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
        self.stats
            .get(key)
            .and_then(|v| {
                v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            })
            .unwrap_or(0)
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

    /// 好友当前对局开始时间（Unix 毫秒）。后台有时给字符串，有时给数字。
    pub fn game_started_ms(&self) -> Option<i64> {
        let raw = self.lol.get("timeStamp")?;
        let ts = raw.as_i64().or_else(|| raw.as_str().and_then(|s| s.trim().parse::<i64>().ok()))?;
        match ts {
            1_000_000_000_000.. => Some(ts),
            1_000_000_000..1_000_000_000_000 => Some(ts * 1000),
            _ => None,
        }
    }
}

impl SkinOwnership {
    pub fn available(&self) -> bool {
        self.owned || self.rental.rented || self.loyalty_reward || self.xbox_gp_reward
    }
}

impl CarouselSkin {
    pub fn is_usable(&self) -> bool {
        !self.disabled && (self.unlocked || self.ownership.available())
    }
}

impl ChildSkin {
    pub fn is_usable(&self) -> bool {
        !self.disabled && (self.unlocked || self.ownership.available())
    }

    pub fn display_name(&self) -> &str {
        if self.short_name.is_empty() { &self.name } else { &self.short_name }
    }
}

impl Summoner {
    pub fn name(&self) -> &str {
        if self.game_name.is_empty() { &self.display_name } else { &self.game_name }
    }
}

impl HonorBallot {
    pub fn candidates(&self) -> &[HonorPlayer] {
        if !self.eligible_allies.is_empty() { &self.eligible_allies } else { &self.eligible_players }
    }
}
