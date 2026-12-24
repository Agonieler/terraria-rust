//! Vanilla Terraria v1.4.6.2 Journey Mode Powers panel UI state (Research, Duplication, Time, Weather, Personal).
//!
//! [`JourneyPowersUiState`] owns presentation state for the five Journey Mode
//! power sections and queues typed [`JourneyUiCommand`] values for the
//! application to route to the simulation. Local state is updated immediately
//! with strict clamping and snapping so widgets always display legal values.

#![forbid(unsafe_code)]

/// Default number of item columns in the duplication grid.
pub const DEFAULT_DUPLICATION_COLUMNS: usize = 7;
/// Minimum Journey Mode difficulty slider value (Journey, 0.5x).
pub const MIN_DIFFICULTY_SLIDER: f32 = 0.5;
/// Maximum Journey Mode difficulty slider value (Master, 3.0x).
pub const MAX_DIFFICULTY_SLIDER: f32 = 3.0;
/// Minimum wind speed slider value.
pub const MIN_WIND_SPEED: f32 = -1.0;
/// Maximum wind speed slider value.
pub const MAX_WIND_SPEED: f32 = 1.0;
/// Minimum rain intensity slider value.
pub const MIN_RAIN_INTENSITY: f32 = 0.0;
/// Maximum rain intensity slider value.
pub const MAX_RAIN_INTENSITY: f32 = 1.0;
/// Minimum enemy spawn rate slider value.
pub const MIN_SPAWN_RATE: f32 = 0.0;
/// Maximum enemy spawn rate slider value.
pub const MAX_SPAWN_RATE: f32 = 10.0;

const DEFAULT_SPAWN_RATE: f32 = 1.0;
const DEFAULT_DIFFICULTY_SLIDER: f32 = 1.0;

fn clamp_finite(value: f32, min: f32, max: f32, nan_fallback: f32) -> f32 {
    if value.is_nan() {
        nan_fallback
    } else {
        value.clamp(min, max)
    }
}

/// Top-level Journey Mode Powers menu sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum JourneyTab {
    /// Sacrifice items to unlock duplication.
    #[default]
    Research,
    /// Browse and duplicate researched items.
    Duplication,
    /// Freeze time and select time presets or speed.
    Time,
    /// Freeze wind and rain and adjust weather sliders.
    Weather,
    /// Godmode, placement range, spawn rate, infection, and difficulty.
    Personal,
}

/// Filter categories in the duplication menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DuplicationCategory {
    /// Every unlocked item.
    #[default]
    All,
    /// Weapons and tools.
    Weapons,
    /// Armor pieces.
    Armor,
    /// Vanity and social items.
    Vanity,
    /// Placeable blocks and walls.
    Blocks,
    /// Furniture and lighting.
    Furniture,
    /// Accessories.
    Accessories,
    /// Consumables such as potions, food, and ammo.
    Consumables,
    /// Crafting materials.
    Materials,
    /// Miscellaneous items.
    Misc,
}

/// Vanilla time-of-day presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimePreset {
    /// Dawn: start of the day (`0.0` ticks, day phase).
    #[default]
    Dawn,
    /// Noon: middle of the day (`27000.0` ticks, day phase).
    Noon,
    /// Dusk: start of the night (`0.0` ticks, night phase).
    Dusk,
    /// Midnight: middle of the night (`16200.0` ticks, night phase).
    Midnight,
}

impl TimePreset {
    /// Vanilla clock ticks for this preset within its day/night phase.
    pub const fn ticks(self) -> f32 {
        match self {
            Self::Dawn | Self::Dusk => 0.0,
            Self::Noon => 27_000.0,
            Self::Midnight => 16_200.0,
        }
    }

    /// Vanilla clock ticks for this preset within its day/night phase.
    pub const fn time_ticks(self) -> f32 {
        self.ticks()
    }

    /// Whether this preset falls in the day phase.
    pub const fn is_day(self) -> bool {
        matches!(self, Self::Dawn | Self::Noon)
    }

    /// Whether this preset falls in the day phase.
    pub const fn day_time(self) -> bool {
        self.is_day()
    }
}

/// Discrete time-speed multipliers available in the Time tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeRate {
    /// Normal speed (1x).
    #[default]
    Normal1x,
    /// Fast (2x).
    Fast2x,
    /// Faster (4x).
    Faster4x,
    /// Fastest (8x).
    Fastest8x,
    /// Turbo (24x).
    Turbo24x,
}

impl TimeRate {
    /// All time rates in menu order.
    pub const ALL: [Self; 5] = [
        Self::Normal1x,
        Self::Fast2x,
        Self::Faster4x,
        Self::Fastest8x,
        Self::Turbo24x,
    ];

    /// Multiplier applied to world time.
    pub const fn multiplier(self) -> f32 {
        match self {
            Self::Normal1x => 1.0,
            Self::Fast2x => 2.0,
            Self::Faster4x => 4.0,
            Self::Fastest8x => 8.0,
            Self::Turbo24x => 24.0,
        }
    }

    /// Multiplier applied to world time.
    pub const fn speed_multiplier(self) -> f32 {
        self.multiplier()
    }
}

/// Named difficulty positions on the Journey Mode difficulty slider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum JourneyDifficultyPreset {
    /// Journey (`0.5x`).
    Journey,
    /// Classic (`1.0x`).
    #[default]
    Classic,
    /// Expert (`2.0x`).
    Expert,
    /// Master (`3.0x`).
    Master,
}

impl JourneyDifficultyPreset {
    /// All presets in ascending slider order.
    pub const ALL: [Self; 4] = [Self::Journey, Self::Classic, Self::Expert, Self::Master];

    /// Exact difficulty multiplier for this preset.
    pub const fn multiplier(self) -> f32 {
        match self {
            Self::Journey => 0.5,
            Self::Classic => 1.0,
            Self::Expert => 2.0,
            Self::Master => 3.0,
        }
    }

    /// Snap a slider value to the nearest named preset.
    ///
    /// The input is clamped to `0.5..=3.0`; non-finite values use the Classic
    /// fallback. Ties favor the lower preset.
    pub fn from_slider(value: f32) -> Self {
        let value = clamp_finite(
            value,
            MIN_DIFFICULTY_SLIDER,
            MAX_DIFFICULTY_SLIDER,
            DEFAULT_DIFFICULTY_SLIDER,
        );
        let mut best = Self::Journey;
        let mut best_distance = (value - best.multiplier()).abs();
        for preset in [Self::Classic, Self::Expert, Self::Master] {
            let distance = (value - preset.multiplier()).abs();
            if distance < best_distance {
                best = preset;
                best_distance = distance;
            }
        }
        best
    }
}

/// One unlocked item shown in the duplication menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicationEntry {
    /// Item identifier.
    pub item_id: u16,
    /// Display name used for searching.
    pub name: String,
    /// Maximum stack granted when duplicating a full stack.
    pub max_stack: u16,
    /// Duplication menu category.
    pub category: DuplicationCategory,
}

impl DuplicationEntry {
    /// Construct an unlocked duplication entry.
    pub fn new(
        item_id: u16,
        name: impl Into<String>,
        max_stack: u16,
        category: DuplicationCategory,
    ) -> Self {
        Self {
            item_id,
            name: name.into(),
            max_stack,
            category,
        }
    }
}

/// Presentation state for the item slot used to research an item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResearchSlotState {
    /// Item currently placed in the research slot, if any.
    pub item_id: Option<u16>,
    /// Display name of the item in the research slot.
    pub item_name: String,
    /// Stack size currently held in the research slot.
    pub stack_in_slot: u16,
    /// Items already sacrificed toward this item's research.
    pub sacrificed_so_far: u16,
    /// Total sacrifices required to unlock duplication.
    pub required_total: u16,
}

impl ResearchSlotState {
    /// Completed fraction of research in `0.0..=1.0`.
    ///
    /// Returns `0.0` for an empty requirement so callers never divide by zero.
    pub fn progress_ratio(&self) -> f32 {
        if self.required_total == 0 {
            0.0
        } else {
            (f32::from(self.sacrificed_so_far) / f32::from(self.required_total)).clamp(0.0, 1.0)
        }
    }

    /// Sacrifices still required, saturating at zero once complete.
    pub fn remaining(&self) -> u16 {
        self.required_total.saturating_sub(self.sacrificed_so_far)
    }

    /// Whether an item is present and research is complete.
    pub fn is_complete(&self) -> bool {
        self.item_id.is_some() && self.required_total > 0 && self.remaining() == 0
    }

    /// Clear the research slot back to its empty default.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Typed interaction intent emitted by the Journey Mode Powers panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JourneyUiCommand {
    /// Sacrifice the stack in the research slot.
    SacrificeSlot,
    /// Duplicate an unlocked item into the player's inventory.
    DuplicateItem {
        /// Item identifier to duplicate.
        item_id: u16,
        /// Number of items to grant.
        stack: u16,
    },
    /// Freeze or unfreeze world time.
    SetTimeFrozen(bool),
    /// Jump to a vanilla time-of-day preset.
    SetTimePreset(TimePreset),
    /// Change the world time speed multiplier.
    SetTimeRate(TimeRate),
    /// Freeze or unfreeze wind.
    SetWindFrozen(bool),
    /// Set normalized wind speed in `-1.0..=1.0`.
    SetWindSpeed(f32),
    /// Freeze or unfreeze rain.
    SetRainFrozen(bool),
    /// Set rain intensity in `0.0..=1.0`.
    SetRainIntensity(f32),
    /// Toggle player invincibility.
    SetGodmode(bool),
    /// Toggle increased block placement range.
    SetPlacementRangeBoost(bool),
    /// Set enemy spawn rate multiplier in `0.0..=10.0`.
    SetSpawnRate(f32),
    /// Toggle disabling biome infection spread.
    SetInfectionSpreadDisabled(bool),
    /// Set the world difficulty multiplier in `0.5..=3.0`.
    SetDifficultySlider(f32),
}

/// Presentation state for the vanilla Journey Mode Powers menu.
#[derive(Clone, Debug, PartialEq)]
pub struct JourneyPowersUiState {
    /// Whether the Journey Mode panel is open.
    pub open: bool,
    /// Whether the current world allows Journey Mode powers.
    pub enabled_in_world: bool,
    /// Active top-level menu tab.
    pub active_tab: JourneyTab,
    /// Research tab item slot and progress.
    pub research_slot: ResearchSlotState,
    /// Duplication tab unlocked item entries.
    pub unlocked_items: Vec<DuplicationEntry>,
    /// Duplication tab category filter.
    pub dup_category: DuplicationCategory,
    /// Duplication tab search query.
    pub search_query: String,
    /// Duplication tab first visible grid row.
    pub scroll_row: usize,
    /// Duplication tab grid column count.
    pub columns: usize,
    /// Time tab freeze toggle.
    pub time_frozen: bool,
    /// Time tab speed rate.
    pub time_rate: TimeRate,
    /// Most recent time-of-day preset selected, if any.
    pub last_preset: Option<TimePreset>,
    /// Weather tab wind freeze toggle.
    pub wind_frozen: bool,
    /// Weather tab wind speed in `-1.0..=1.0`.
    pub wind_speed: f32,
    /// Weather tab rain freeze toggle.
    pub rain_frozen: bool,
    /// Weather tab rain intensity in `0.0..=1.0`.
    pub rain_intensity: f32,
    /// Personal tab godmode toggle.
    pub godmode: bool,
    /// Personal tab placement range boost toggle.
    pub placement_range_boost: bool,
    /// Personal tab enemy spawn rate in `0.0..=10.0`.
    pub spawn_rate: f32,
    /// Personal tab infection spread disabled toggle.
    pub infection_spread_disabled: bool,
    /// Personal tab difficulty slider in `0.5..=3.0`.
    pub difficulty_slider: f32,
    commands: Vec<JourneyUiCommand>,
}

impl Default for JourneyPowersUiState {
    fn default() -> Self {
        Self {
            open: false,
            enabled_in_world: false,
            active_tab: JourneyTab::Research,
            research_slot: ResearchSlotState::default(),
            unlocked_items: Vec::new(),
            dup_category: DuplicationCategory::All,
            search_query: String::new(),
            scroll_row: 0,
            columns: DEFAULT_DUPLICATION_COLUMNS,
            time_frozen: false,
            time_rate: TimeRate::Normal1x,
            last_preset: None,
            wind_frozen: false,
            wind_speed: 0.0,
            rain_frozen: false,
            rain_intensity: 0.0,
            godmode: false,
            placement_range_boost: false,
            spawn_rate: DEFAULT_SPAWN_RATE,
            infection_spread_disabled: false,
            difficulty_slider: DEFAULT_DIFFICULTY_SLIDER,
            commands: Vec::new(),
        }
    }
}

impl JourneyPowersUiState {
    /// Create closed Journey Mode panel state with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a command for the application to route after presenting a frame.
    fn queue(&mut self, command: JourneyUiCommand) {
        self.commands.push(command);
    }

    /// Borrow commands queued since the last drain.
    pub fn pending_commands(&self) -> &[JourneyUiCommand] {
        &self.commands
    }

    /// Drain queued commands for delivery to the simulation or shell.
    pub fn take_commands(&mut self) -> Vec<JourneyUiCommand> {
        std::mem::take(&mut self.commands)
    }

    /// Open the Journey Mode panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Open the Journey Mode panel.
    pub fn open_panel(&mut self) {
        self.open = true;
    }

    /// Close the Journey Mode panel.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Close the Journey Mode panel.
    pub fn close_panel(&mut self) {
        self.open = false;
    }

    /// Set whether the Journey Mode panel is open.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    /// Toggle the Journey Mode panel open state.
    pub fn toggle_open(&mut self) {
        self.open = !self.open;
    }

    /// Set whether Journey Mode powers are enabled in the current world.
    pub fn set_enabled_in_world(&mut self, enabled: bool) {
        self.enabled_in_world = enabled;
    }

    /// Switch the active top-level tab.
    pub fn set_active_tab(&mut self, tab: JourneyTab) {
        self.active_tab = tab;
    }

    /// Switch the active top-level tab.
    pub fn set_tab(&mut self, tab: JourneyTab) {
        self.active_tab = tab;
    }

    /// Clear the research slot.
    pub fn clear_research_slot(&mut self) {
        self.research_slot.clear();
    }

    /// Replace the research slot contents.
    pub fn set_research_slot(&mut self, slot: ResearchSlotState) {
        self.research_slot = slot;
    }

    /// Whether the research slot currently has a valid sacrifice request.
    pub fn can_sacrifice(&self) -> bool {
        self.research_slot.item_id.is_some() && self.research_slot.remaining() > 0
    }

    /// Queue a sacrifice for the item currently in the research slot.
    ///
    /// Does nothing when the slot is empty or its research is complete.
    pub fn request_sacrifice(&mut self) {
        if self.can_sacrifice() {
            self.queue(JourneyUiCommand::SacrificeSlot);
        }
    }

    /// Unlocked items matching the active category and search query, in
    /// original menu order.
    pub fn filtered_duplication_items(&self) -> Vec<&DuplicationEntry> {
        let query = self.search_query.trim().to_lowercase();
        self.unlocked_items
            .iter()
            .filter(|entry| {
                self.dup_category == DuplicationCategory::All || entry.category == self.dup_category
            })
            .filter(|entry| query.is_empty() || entry.name.to_lowercase().contains(query.as_str()))
            .collect()
    }

    /// Number of grid rows for the currently filtered duplication items.
    pub fn duplication_row_count(&self) -> usize {
        let count = self.filtered_duplication_items().len();
        count.div_ceil(self.columns.max(1))
    }

    /// Maximum valid first-visible row for the duplication grid.
    pub fn max_scroll_row(&self) -> usize {
        self.duplication_row_count().saturating_sub(1)
    }

    /// Set the duplication category filter and reset the scroll position.
    pub fn set_duplication_category(&mut self, category: DuplicationCategory) {
        self.dup_category = category;
        self.scroll_row = 0;
    }

    /// Set the duplication category filter and reset the scroll position.
    pub fn set_dup_category(&mut self, category: DuplicationCategory) {
        self.set_duplication_category(category);
    }

    /// Set the duplication search query and reset the scroll position.
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
        self.scroll_row = 0;
    }

    /// Set the duplication grid column count, clamping to at least one.
    pub fn set_columns(&mut self, columns: usize) {
        self.columns = columns.max(1);
        self.clamp_scroll_row();
    }

    /// Clamp the duplication scroll row to the active filtered item rows.
    pub fn clamp_scroll_row(&mut self) {
        self.scroll_row = self.scroll_row.min(self.max_scroll_row());
    }

    /// Set the first visible duplication row, clamping to the grid bounds.
    pub fn set_scroll_row(&mut self, row: usize) {
        self.scroll_row = row.min(self.max_scroll_row());
    }

    /// Scroll the duplication grid by a signed row delta, clamped to bounds.
    pub fn scroll_duplication_rows(&mut self, delta: i32) {
        let next = if delta >= 0 {
            self.scroll_row.saturating_add(delta as usize)
        } else {
            self.scroll_row
                .saturating_sub(delta.unsigned_abs() as usize)
        };
        self.set_scroll_row(next);
    }

    /// Click an unlocked duplication entry.
    ///
    /// `full_stack` grants the entry's maximum stack (at least one); otherwise
    /// one item is requested. Unknown or locked item IDs emit no command.
    pub fn click_duplicate_item(&mut self, item_id: u16, full_stack: bool) {
        let Some(entry) = self
            .unlocked_items
            .iter()
            .find(|entry| entry.item_id == item_id)
        else {
            return;
        };
        let max_stack = entry.max_stack.max(1);
        let stack = if full_stack { max_stack } else { 1 };
        self.queue(JourneyUiCommand::DuplicateItem { item_id, stack });
    }

    /// Freeze or unfreeze world time.
    pub fn set_time_frozen(&mut self, frozen: bool) {
        self.time_frozen = frozen;
        self.queue(JourneyUiCommand::SetTimeFrozen(frozen));
    }

    /// Toggle world time freeze.
    pub fn toggle_time_frozen(&mut self) {
        self.set_time_frozen(!self.time_frozen);
    }

    /// Jump to a vanilla time-of-day preset.
    pub fn set_time_preset(&mut self, preset: TimePreset) {
        self.last_preset = Some(preset);
        self.queue(JourneyUiCommand::SetTimePreset(preset));
    }

    /// Jump to a vanilla time-of-day preset.
    pub fn apply_time_preset(&mut self, preset: TimePreset) {
        self.set_time_preset(preset);
    }

    /// Set the time speed rate.
    pub fn set_time_rate(&mut self, rate: TimeRate) {
        self.time_rate = rate;
        self.queue(JourneyUiCommand::SetTimeRate(rate));
    }

    /// Freeze or unfreeze wind.
    pub fn set_wind_frozen(&mut self, frozen: bool) {
        self.wind_frozen = frozen;
        self.queue(JourneyUiCommand::SetWindFrozen(frozen));
    }

    /// Toggle wind freeze.
    pub fn toggle_wind_frozen(&mut self) {
        self.set_wind_frozen(!self.wind_frozen);
    }

    /// Set wind speed, clamped to `-1.0..=1.0`.
    pub fn set_wind_speed(&mut self, speed: f32) {
        let speed = clamp_finite(speed, MIN_WIND_SPEED, MAX_WIND_SPEED, 0.0);
        self.wind_speed = speed;
        self.queue(JourneyUiCommand::SetWindSpeed(speed));
    }

    /// Freeze or unfreeze rain.
    pub fn set_rain_frozen(&mut self, frozen: bool) {
        self.rain_frozen = frozen;
        self.queue(JourneyUiCommand::SetRainFrozen(frozen));
    }

    /// Toggle rain freeze.
    pub fn toggle_rain_frozen(&mut self) {
        self.set_rain_frozen(!self.rain_frozen);
    }

    /// Set rain intensity, clamped to `0.0..=1.0`.
    pub fn set_rain_intensity(&mut self, intensity: f32) {
        let intensity = clamp_finite(intensity, MIN_RAIN_INTENSITY, MAX_RAIN_INTENSITY, 0.0);
        self.rain_intensity = intensity;
        self.queue(JourneyUiCommand::SetRainIntensity(intensity));
    }

    /// Toggle player invincibility.
    pub fn set_godmode(&mut self, enabled: bool) {
        self.godmode = enabled;
        self.queue(JourneyUiCommand::SetGodmode(enabled));
    }

    /// Toggle player invincibility.
    pub fn toggle_godmode(&mut self) {
        self.set_godmode(!self.godmode);
    }

    /// Toggle increased block placement range.
    pub fn set_placement_range_boost(&mut self, enabled: bool) {
        self.placement_range_boost = enabled;
        self.queue(JourneyUiCommand::SetPlacementRangeBoost(enabled));
    }

    /// Toggle increased block placement range.
    pub fn toggle_placement_range_boost(&mut self) {
        self.set_placement_range_boost(!self.placement_range_boost);
    }

    /// Set the enemy spawn rate multiplier, clamped to `0.0..=10.0`.
    pub fn set_spawn_rate(&mut self, rate: f32) {
        let rate = clamp_finite(rate, MIN_SPAWN_RATE, MAX_SPAWN_RATE, DEFAULT_SPAWN_RATE);
        self.spawn_rate = rate;
        self.queue(JourneyUiCommand::SetSpawnRate(rate));
    }

    /// Toggle disabling biome infection spread.
    pub fn set_infection_spread_disabled(&mut self, disabled: bool) {
        self.infection_spread_disabled = disabled;
        self.queue(JourneyUiCommand::SetInfectionSpreadDisabled(disabled));
    }

    /// Toggle disabling biome infection spread.
    pub fn toggle_infection_spread_disabled(&mut self) {
        self.set_infection_spread_disabled(!self.infection_spread_disabled);
    }

    /// Set the difficulty slider, clamped to `0.5..=3.0`.
    pub fn set_difficulty_slider(&mut self, value: f32) {
        let value = clamp_finite(
            value,
            MIN_DIFFICULTY_SLIDER,
            MAX_DIFFICULTY_SLIDER,
            DEFAULT_DIFFICULTY_SLIDER,
        );
        self.difficulty_slider = value;
        self.queue(JourneyUiCommand::SetDifficultySlider(value));
    }

    /// Set the difficulty slider to an exact named preset multiplier.
    pub fn set_difficulty_preset(&mut self, preset: JourneyDifficultyPreset) {
        self.set_difficulty_slider(preset.multiplier());
    }

    /// Nearest named preset for the current difficulty slider value.
    pub fn difficulty_preset(&self) -> JourneyDifficultyPreset {
        JourneyDifficultyPreset::from_slider(self.difficulty_slider)
    }

    /// Current difficulty slider snapped to the nearest preset multiplier.
    pub fn snapped_difficulty(&self) -> f32 {
        self.difficulty_preset().multiplier()
    }

    /// Snap the stored difficulty slider to the nearest preset position.
    pub fn snap_difficulty_to_preset(&mut self) -> JourneyDifficultyPreset {
        let preset = self.difficulty_preset();
        self.set_difficulty_slider(preset.multiplier());
        preset
    }

    /// Clamp all float sliders and layout fields back into legal ranges.
    ///
    /// Useful after the public fields are bound directly by a view.
    pub fn clamp(&mut self) {
        self.wind_speed = clamp_finite(self.wind_speed, MIN_WIND_SPEED, MAX_WIND_SPEED, 0.0);
        self.rain_intensity = clamp_finite(
            self.rain_intensity,
            MIN_RAIN_INTENSITY,
            MAX_RAIN_INTENSITY,
            0.0,
        );
        self.spawn_rate = clamp_finite(
            self.spawn_rate,
            MIN_SPAWN_RATE,
            MAX_SPAWN_RATE,
            DEFAULT_SPAWN_RATE,
        );
        self.difficulty_slider = clamp_finite(
            self.difficulty_slider,
            MIN_DIFFICULTY_SLIDER,
            MAX_DIFFICULTY_SLIDER,
            DEFAULT_DIFFICULTY_SLIDER,
        );
        self.columns = self.columns.max(1);
        self.clamp_scroll_row();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<DuplicationEntry> {
        vec![
            DuplicationEntry::new(1, "Copper Shortsword", 1, DuplicationCategory::Weapons),
            DuplicationEntry::new(2, "Iron Helmet", 1, DuplicationCategory::Armor),
            DuplicationEntry::new(3, "Dirt Block", 999, DuplicationCategory::Blocks),
            DuplicationEntry::new(4, "Torch", 999, DuplicationCategory::Furniture),
            DuplicationEntry::new(5, "Shackle", 1, DuplicationCategory::Accessories),
            DuplicationEntry::new(6, "Healing Potion", 30, DuplicationCategory::Consumables),
            DuplicationEntry::new(7, "Iron Bar", 999, DuplicationCategory::Materials),
            DuplicationEntry::new(8, "Golden Bunny", 1, DuplicationCategory::Misc),
            DuplicationEntry::new(9, "Star Cloak", 1, DuplicationCategory::Accessories),
            DuplicationEntry::new(10, "Dirt Wall", 999, DuplicationCategory::Blocks),
        ]
    }

    #[test]
    fn defaults_match_vanilla_panel() {
        let state = JourneyPowersUiState::new();
        assert!(!state.open);
        assert!(!state.enabled_in_world);
        assert_eq!(state.active_tab, JourneyTab::Research);
        assert_eq!(state.research_slot, ResearchSlotState::default());
        assert!(state.unlocked_items.is_empty());
        assert_eq!(state.dup_category, DuplicationCategory::All);
        assert!(state.search_query.is_empty());
        assert_eq!(state.scroll_row, 0);
        assert_eq!(state.columns, 7);
        assert!(!state.time_frozen);
        assert_eq!(state.time_rate, TimeRate::Normal1x);
        assert_eq!(state.last_preset, None);
        assert!(!state.wind_frozen);
        assert_eq!(state.wind_speed, 0.0);
        assert!(!state.rain_frozen);
        assert_eq!(state.rain_intensity, 0.0);
        assert!(!state.godmode);
        assert!(!state.placement_range_boost);
        assert_eq!(state.spawn_rate, 1.0);
        assert!(!state.infection_spread_disabled);
        assert_eq!(state.difficulty_slider, 1.0);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Classic);
        assert!(state.pending_commands().is_empty());
    }

    #[test]
    fn panel_open_close_and_all_tabs() {
        let mut state = JourneyPowersUiState::default();
        state.open();
        assert!(state.open);
        state.toggle_open();
        assert!(!state.open);
        state.open_panel();
        assert!(state.open);
        state.close();
        assert!(!state.open);
        state.close_panel();
        assert!(!state.open);
        state.set_open(true);
        assert!(state.open);
        state.set_open(false);
        assert!(!state.open);
        state.set_enabled_in_world(true);
        assert!(state.enabled_in_world);

        for tab in [
            JourneyTab::Duplication,
            JourneyTab::Time,
            JourneyTab::Weather,
            JourneyTab::Personal,
            JourneyTab::Research,
        ] {
            state.set_active_tab(tab);
            assert_eq!(state.active_tab, tab);
        }
        state.set_tab(JourneyTab::Personal);
        assert_eq!(state.active_tab, JourneyTab::Personal);
        assert!(state.take_commands().is_empty());
    }

    #[test]
    fn time_presets_have_vanilla_ticks_and_day_phase() {
        assert_eq!(TimePreset::Dawn.ticks(), 0.0);
        assert!(TimePreset::Dawn.is_day());
        assert_eq!(TimePreset::Noon.ticks(), 27_000.0);
        assert!(TimePreset::Noon.is_day());
        assert_eq!(TimePreset::Dusk.ticks(), 0.0);
        assert!(!TimePreset::Dusk.is_day());
        assert_eq!(TimePreset::Midnight.ticks(), 16_200.0);
        assert!(!TimePreset::Midnight.is_day());
        assert!(TimePreset::Midnight.day_time() == TimePreset::Midnight.is_day());
        assert_eq!(TimePreset::Noon.time_ticks(), 27_000.0);
    }

    #[test]
    fn time_rate_multipliers_cover_vanilla_steps() {
        assert_eq!(TimeRate::Normal1x.multiplier(), 1.0);
        assert_eq!(TimeRate::Fast2x.multiplier(), 2.0);
        assert_eq!(TimeRate::Faster4x.multiplier(), 4.0);
        assert_eq!(TimeRate::Fastest8x.multiplier(), 8.0);
        assert_eq!(TimeRate::Turbo24x.multiplier(), 24.0);
        assert_eq!(TimeRate::Turbo24x.speed_multiplier(), 24.0);
    }

    #[test]
    fn time_controls_update_state_and_queue_commands() {
        let mut state = JourneyPowersUiState::default();
        state.set_time_frozen(true);
        state.set_time_preset(TimePreset::Noon);
        state.set_time_rate(TimeRate::Faster4x);
        assert!(state.time_frozen);
        assert_eq!(state.last_preset, Some(TimePreset::Noon));
        assert_eq!(state.time_rate, TimeRate::Faster4x);

        state.toggle_time_frozen();
        state.apply_time_preset(TimePreset::Midnight);
        assert!(!state.time_frozen);
        assert_eq!(state.last_preset, Some(TimePreset::Midnight));

        assert_eq!(
            state.take_commands(),
            vec![
                JourneyUiCommand::SetTimeFrozen(true),
                JourneyUiCommand::SetTimePreset(TimePreset::Noon),
                JourneyUiCommand::SetTimeRate(TimeRate::Faster4x),
                JourneyUiCommand::SetTimeFrozen(false),
                JourneyUiCommand::SetTimePreset(TimePreset::Midnight),
            ]
        );
        assert!(state.pending_commands().is_empty());
    }

    #[test]
    fn weather_controls_update_and_clamp() {
        let mut state = JourneyPowersUiState::default();
        state.set_wind_frozen(true);
        state.set_wind_speed(0.25);
        state.set_rain_frozen(true);
        state.set_rain_intensity(0.75);
        assert!(state.wind_frozen);
        assert_eq!(state.wind_speed, 0.25);
        assert!(state.rain_frozen);
        assert_eq!(state.rain_intensity, 0.75);

        state.set_wind_speed(-5.0);
        assert_eq!(state.wind_speed, -1.0);
        state.set_wind_speed(5.0);
        assert_eq!(state.wind_speed, 1.0);
        state.set_wind_speed(f32::NAN);
        assert_eq!(state.wind_speed, 0.0);
        state.set_wind_speed(f32::INFINITY);
        assert_eq!(state.wind_speed, 1.0);

        state.set_rain_intensity(-0.5);
        assert_eq!(state.rain_intensity, 0.0);
        state.set_rain_intensity(2.0);
        assert_eq!(state.rain_intensity, 1.0);
        state.set_rain_intensity(f32::NAN);
        assert_eq!(state.rain_intensity, 0.0);

        state.toggle_wind_frozen();
        state.toggle_rain_frozen();
        assert!(!state.wind_frozen);
        assert!(!state.rain_frozen);

        let commands = state.take_commands();
        assert_eq!(
            commands,
            vec![
                JourneyUiCommand::SetWindFrozen(true),
                JourneyUiCommand::SetWindSpeed(0.25),
                JourneyUiCommand::SetRainFrozen(true),
                JourneyUiCommand::SetRainIntensity(0.75),
                JourneyUiCommand::SetWindSpeed(-1.0),
                JourneyUiCommand::SetWindSpeed(1.0),
                JourneyUiCommand::SetWindSpeed(0.0),
                JourneyUiCommand::SetWindSpeed(1.0),
                JourneyUiCommand::SetRainIntensity(0.0),
                JourneyUiCommand::SetRainIntensity(1.0),
                JourneyUiCommand::SetRainIntensity(0.0),
                JourneyUiCommand::SetWindFrozen(false),
                JourneyUiCommand::SetRainFrozen(false),
            ]
        );
    }

    #[test]
    fn personal_power_toggles_and_spawn_rate_clamping() {
        let mut state = JourneyPowersUiState::default();
        state.set_godmode(true);
        state.set_placement_range_boost(true);
        state.set_infection_spread_disabled(true);
        assert!(state.godmode);
        assert!(state.placement_range_boost);
        assert!(state.infection_spread_disabled);

        state.set_spawn_rate(0.0);
        assert_eq!(state.spawn_rate, 0.0);
        state.set_spawn_rate(10.0);
        assert_eq!(state.spawn_rate, 10.0);
        state.set_spawn_rate(-1.0);
        assert_eq!(state.spawn_rate, 0.0);
        state.set_spawn_rate(99.0);
        assert_eq!(state.spawn_rate, 10.0);
        state.set_spawn_rate(f32::NAN);
        assert_eq!(state.spawn_rate, 1.0);
        state.set_spawn_rate(2.5);
        assert_eq!(state.spawn_rate, 2.5);

        state.toggle_godmode();
        state.toggle_placement_range_boost();
        state.toggle_infection_spread_disabled();
        assert!(!state.godmode);
        assert!(!state.placement_range_boost);
        assert!(!state.infection_spread_disabled);

        assert_eq!(
            state.take_commands(),
            vec![
                JourneyUiCommand::SetGodmode(true),
                JourneyUiCommand::SetPlacementRangeBoost(true),
                JourneyUiCommand::SetInfectionSpreadDisabled(true),
                JourneyUiCommand::SetSpawnRate(0.0),
                JourneyUiCommand::SetSpawnRate(10.0),
                JourneyUiCommand::SetSpawnRate(0.0),
                JourneyUiCommand::SetSpawnRate(10.0),
                JourneyUiCommand::SetSpawnRate(1.0),
                JourneyUiCommand::SetSpawnRate(2.5),
                JourneyUiCommand::SetGodmode(false),
                JourneyUiCommand::SetPlacementRangeBoost(false),
                JourneyUiCommand::SetInfectionSpreadDisabled(false),
            ]
        );
    }

    #[test]
    fn difficulty_presets_multipliers_and_slider_snapping() {
        assert_eq!(JourneyDifficultyPreset::Journey.multiplier(), 0.5);
        assert_eq!(JourneyDifficultyPreset::Classic.multiplier(), 1.0);
        assert_eq!(JourneyDifficultyPreset::Expert.multiplier(), 2.0);
        assert_eq!(JourneyDifficultyPreset::Master.multiplier(), 3.0);

        assert_eq!(
            JourneyDifficultyPreset::from_slider(0.5),
            JourneyDifficultyPreset::Journey
        );
        assert_eq!(
            JourneyDifficultyPreset::from_slider(0.7),
            JourneyDifficultyPreset::Journey
        );
        assert_eq!(
            JourneyDifficultyPreset::from_slider(1.4),
            JourneyDifficultyPreset::Classic
        );
        assert_eq!(
            JourneyDifficultyPreset::from_slider(2.2),
            JourneyDifficultyPreset::Expert
        );
        assert_eq!(
            JourneyDifficultyPreset::from_slider(2.9),
            JourneyDifficultyPreset::Master
        );

        let mut state = JourneyPowersUiState::default();
        state.set_difficulty_slider(0.1);
        assert_eq!(state.difficulty_slider, 0.5);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Journey);

        state.set_difficulty_slider(9.0);
        assert_eq!(state.difficulty_slider, 3.0);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Master);
        assert_eq!(state.snapped_difficulty(), 3.0);

        state.set_difficulty_slider(1.75);
        assert_eq!(state.difficulty_slider, 1.75);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Expert);
        assert_eq!(state.snapped_difficulty(), 2.0);

        state.set_difficulty_slider(f32::NAN);
        assert_eq!(state.difficulty_slider, 1.0);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Classic);
        state.set_difficulty_preset(JourneyDifficultyPreset::Journey);
        assert_eq!(state.difficulty_slider, 0.5);
        assert_eq!(state.difficulty_preset(), JourneyDifficultyPreset::Journey);
        assert_eq!(
            state.snap_difficulty_to_preset(),
            JourneyDifficultyPreset::Journey
        );
    }

    #[test]
    fn research_progress_ratio_and_remaining() {
        let empty = ResearchSlotState::default();
        assert_eq!(empty.progress_ratio(), 0.0);
        assert_eq!(empty.remaining(), 0);
        assert!(!empty.is_complete());

        let partial = ResearchSlotState {
            item_id: Some(3),
            item_name: "Dirt Block".to_string(),
            stack_in_slot: 20,
            sacrificed_so_far: 25,
            required_total: 100,
        };
        assert_eq!(partial.progress_ratio(), 0.25);
        assert_eq!(partial.remaining(), 75);
        assert!(!partial.is_complete());

        let complete = ResearchSlotState {
            sacrificed_so_far: 120,
            required_total: 100,
            ..partial
        };
        assert_eq!(complete.progress_ratio(), 1.0);
        assert_eq!(complete.remaining(), 0);
        assert!(complete.is_complete());

        let no_requirement = ResearchSlotState {
            required_total: 0,
            ..complete
        };
        assert_eq!(no_requirement.progress_ratio(), 0.0);
        assert_eq!(no_requirement.remaining(), 0);
        assert!(!no_requirement.is_complete());
    }

    #[test]
    fn research_slot_and_sacrifice_requests() {
        let mut state = JourneyPowersUiState::default();
        assert_eq!(state.active_tab, JourneyTab::Research);
        assert!(!state.can_sacrifice());
        state.request_sacrifice();
        assert!(state.take_commands().is_empty());

        state.set_research_slot(ResearchSlotState {
            item_id: Some(3),
            item_name: "Dirt Block".to_string(),
            stack_in_slot: 50,
            sacrificed_so_far: 25,
            required_total: 100,
        });
        assert!(state.can_sacrifice());
        state.request_sacrifice();
        assert_eq!(state.take_commands(), vec![JourneyUiCommand::SacrificeSlot]);

        state.research_slot.sacrificed_so_far = 100;
        assert!(!state.can_sacrifice());
        state.request_sacrifice();
        assert!(state.take_commands().is_empty());

        state.clear_research_slot();
        assert_eq!(state.research_slot, ResearchSlotState::default());
    }

    #[test]
    fn duplication_search_is_case_insensitive_and_trims() {
        let mut state = JourneyPowersUiState {
            unlocked_items: sample_entries(),
            ..Default::default()
        };

        state.set_search_query("  DIRT  ");
        let ids: Vec<u16> = state
            .filtered_duplication_items()
            .iter()
            .map(|entry| entry.item_id)
            .collect();
        assert_eq!(ids, vec![3, 10]);
        assert_eq!(state.search_query, "  DIRT  ");

        state.set_search_query("potion");
        let names: Vec<&str> = state
            .filtered_duplication_items()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["Healing Potion"]);

        state.set_search_query("no such item");
        assert!(state.filtered_duplication_items().is_empty());

        state.set_search_query("");
        assert_eq!(state.filtered_duplication_items().len(), 10);
    }

    #[test]
    fn duplication_category_filter_and_all() {
        let mut state = JourneyPowersUiState {
            unlocked_items: sample_entries(),
            ..Default::default()
        };

        state.set_duplication_category(DuplicationCategory::Accessories);
        let ids: Vec<u16> = state
            .filtered_duplication_items()
            .iter()
            .map(|entry| entry.item_id)
            .collect();
        assert_eq!(ids, vec![5, 9]);

        state.set_dup_category(DuplicationCategory::Blocks);
        assert_eq!(state.dup_category, DuplicationCategory::Blocks);
        assert_eq!(state.filtered_duplication_items().len(), 2);

        state.set_search_query("dirt");
        let ids: Vec<u16> = state
            .filtered_duplication_items()
            .iter()
            .map(|entry| entry.item_id)
            .collect();
        assert_eq!(ids, vec![3, 10]);

        state.set_duplication_category(DuplicationCategory::All);
        assert_eq!(state.filtered_duplication_items().len(), 2);
        for category in [
            DuplicationCategory::Weapons,
            DuplicationCategory::Armor,
            DuplicationCategory::Vanity,
            DuplicationCategory::Furniture,
            DuplicationCategory::Consumables,
            DuplicationCategory::Materials,
            DuplicationCategory::Misc,
        ] {
            state.set_duplication_category(category);
            assert!(
                state
                    .filtered_duplication_items()
                    .iter()
                    .all(|entry| entry.category == category)
            );
        }
    }

    #[test]
    fn duplication_scroll_clamps_to_filtered_rows() {
        let mut state = JourneyPowersUiState {
            unlocked_items: sample_entries(),
            ..Default::default()
        };
        assert_eq!(state.columns, 7);
        assert_eq!(state.duplication_row_count(), 2);
        assert_eq!(state.max_scroll_row(), 1);

        state.set_scroll_row(99);
        assert_eq!(state.scroll_row, 1);
        state.scroll_duplication_rows(-5);
        assert_eq!(state.scroll_row, 0);
        state.scroll_duplication_rows(3);
        assert_eq!(state.scroll_row, 1);

        state.set_search_query("potion");
        assert_eq!(state.scroll_row, 0);
        assert_eq!(state.duplication_row_count(), 1);
        assert_eq!(state.max_scroll_row(), 0);
        state.set_scroll_row(5);
        assert_eq!(state.scroll_row, 0);

        state.set_search_query("");
        state.set_columns(3);
        assert_eq!(state.columns, 3);
        assert_eq!(state.duplication_row_count(), 4);
        assert_eq!(state.max_scroll_row(), 3);
        state.set_scroll_row(2);
        assert_eq!(state.scroll_row, 2);
        state.set_columns(0);
        assert_eq!(state.columns, 1);
        assert_eq!(state.duplication_row_count(), 10);
        assert_eq!(state.scroll_row, 2);
    }

    #[test]
    fn duplication_click_queues_full_or_single_stack() {
        let mut state = JourneyPowersUiState {
            unlocked_items: sample_entries(),
            ..Default::default()
        };

        state.click_duplicate_item(3, true);
        state.click_duplicate_item(3, false);
        state.click_duplicate_item(999, true);
        state.unlocked_items.push(DuplicationEntry::new(
            11,
            "Zero Stack".to_string(),
            0,
            DuplicationCategory::Misc,
        ));
        state.click_duplicate_item(11, true);

        assert_eq!(
            state.take_commands(),
            vec![
                JourneyUiCommand::DuplicateItem {
                    item_id: 3,
                    stack: 999,
                },
                JourneyUiCommand::DuplicateItem {
                    item_id: 3,
                    stack: 1,
                },
                JourneyUiCommand::DuplicateItem {
                    item_id: 11,
                    stack: 1,
                },
            ]
        );
    }

    #[test]
    fn commands_drain_in_order_and_clear() {
        let mut state = JourneyPowersUiState::default();
        state.set_godmode(true);
        state.set_wind_speed(-2.0);
        state.set_time_rate(TimeRate::Fastest8x);
        state.set_difficulty_slider(4.0);
        assert_eq!(state.pending_commands().len(), 4);

        let commands = state.take_commands();
        assert_eq!(
            commands,
            vec![
                JourneyUiCommand::SetGodmode(true),
                JourneyUiCommand::SetWindSpeed(-1.0),
                JourneyUiCommand::SetTimeRate(TimeRate::Fastest8x),
                JourneyUiCommand::SetDifficultySlider(3.0),
            ]
        );
        assert!(state.pending_commands().is_empty());
        assert!(state.take_commands().is_empty());
    }

    #[test]
    fn clamp_sanitizes_direct_field_mutations() {
        let mut state = JourneyPowersUiState {
            unlocked_items: sample_entries(),
            wind_speed: 10.0,
            rain_intensity: -2.0,
            spawn_rate: 100.0,
            difficulty_slider: -1.0,
            columns: 0,
            scroll_row: 50,
            ..Default::default()
        };
        state.clamp();

        assert_eq!(state.wind_speed, 1.0);
        assert_eq!(state.rain_intensity, 0.0);
        assert_eq!(state.spawn_rate, 10.0);
        assert_eq!(state.difficulty_slider, 0.5);
        assert_eq!(state.columns, 1);
        assert_eq!(state.scroll_row, 9);
        assert!(state.take_commands().is_empty());
    }
}
