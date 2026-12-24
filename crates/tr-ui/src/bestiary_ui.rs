//! Vanilla Terraria v1.4.6.2 Bestiary panel UI state, search/filter/sort, and detail view.
//!
//! The Bestiary is a presentation-only catalog: the simulation owns kill
//! counts and the application routes [`BestiaryUiState::sync_kills`] updates
//! into these view models. Entries unlock progressively at the vanilla kill
//! thresholds (1, 10, 25, and 50), while bosses and town NPCs unlock their
//! full entry on first contact.
#![forbid(unsafe_code)]

use std::cmp::Ordering;

/// Default number of Bestiary columns, matching the vanilla seven-column grid.
pub const DEFAULT_BESTIARY_COLUMNS: usize = 7;
/// Default number of Bestiary rows visible at once.
pub const DEFAULT_BESTIARY_VISIBLE_ROWS: usize = 5;

/// Progressive reveal stage for a Bestiary entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BestiaryUnlockTier {
    /// No kills recorded yet: the card shows as a locked silhouette.
    #[default]
    Locked,
    /// At least one kill: portrait, name, and biome tags are visible.
    Encountered,
    /// At least ten kills: life, damage, defense, knockback, and flavor text.
    BasicStats,
    /// At least twenty-five kills: the list of dropped items is visible.
    DropsKnown,
    /// At least fifty kills (or first contact for bosses and town NPCs): exact
    /// drop percentages are visible.
    FullDetail,
}

/// Return the vanilla Bestiary reveal tier for `kills`.
///
/// Standard enemies unlock at 0/1/10/25/50 kills. Bosses and town NPCs fully
/// unlock as soon as they are encountered or spoken to (`is_boss_or_town`).
pub const fn unlock_tier_for_kills(kills: u32, is_boss_or_town: bool) -> BestiaryUnlockTier {
    if kills == 0 {
        BestiaryUnlockTier::Locked
    } else if is_boss_or_town || kills >= 50 {
        BestiaryUnlockTier::FullDetail
    } else if kills >= 25 {
        BestiaryUnlockTier::DropsKnown
    } else if kills >= 10 {
        BestiaryUnlockTier::BasicStats
    } else {
        BestiaryUnlockTier::Encountered
    }
}

/// Vanilla Bestiary filter tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BestiaryFilter {
    /// Show every entry; selecting it clears other active filters.
    #[default]
    All,
    /// Surface layer enemies.
    Surface,
    /// Underground layer enemies.
    Underground,
    /// Cavern layer enemies.
    Cavern,
    /// Forest biome entries.
    Forest,
    /// Snow biome entries.
    Snow,
    /// Desert biome entries.
    Desert,
    /// Jungle biome entries.
    Jungle,
    /// Ocean biome entries.
    Ocean,
    /// Corruption biome entries.
    Corruption,
    /// Crimson biome entries.
    Crimson,
    /// Hallow biome entries.
    Hallow,
    /// Underworld enemies.
    Underworld,
    /// Dungeon enemies and residents.
    Dungeon,
    /// Jungle Temple entries.
    Temple,
    /// Boss and mini-boss encounters.
    Bosses,
    /// Friendly town NPCs.
    TownNpcs,
    /// Catchable or ambient critters.
    Critters,
    /// Invasion, moon, and seasonal event enemies.
    Events,
    /// Hardmode-only entries.
    Hardmode,
}

/// Sort key for the Bestiary grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BestiarySort {
    /// Numeric Bestiary entry ID.
    #[default]
    BestiaryId,
    /// Case-insensitive display name.
    Alphabetical,
    /// Rarity stars, low to high.
    Rarity,
    /// Attack damage.
    Attack,
    /// Defense.
    Defense,
    /// Maximum life.
    MaxLife,
    /// Coin drop value in copper.
    Coins,
    /// Recorded kill count.
    Kills,
}

/// One possible item drop listed on a Bestiary card.
#[derive(Clone, Debug, PartialEq)]
pub struct BestiaryDropEntry {
    /// Vanilla item ID of the dropped item.
    pub item_id: u16,
    /// Display name of the dropped item.
    pub item_name: String,
    /// Drop chance as a percentage in `0.0..=100.0`.
    pub chance_percent: f32,
    /// Minimum stack size when the drop rolls.
    pub min_stack: u16,
    /// Maximum stack size when the drop rolls.
    pub max_stack: u16,
}

/// View model for a single Bestiary card.
#[derive(Clone, Debug, PartialEq)]
pub struct BestiaryNpcCard {
    /// Stable Bestiary entry ID (matching the NPC ID in this compact catalog).
    pub bestiary_id: u16,
    /// Vanilla NPC ID used to match simulation kill updates.
    pub npc_id: u16,
    /// Entry display name.
    pub name: String,
    /// Flavor description shown once basic stats unlock.
    pub description: String,
    /// Recorded kills (or talks, represented as one for town NPCs).
    pub kills: u32,
    /// Whether this entry is a boss or mini-boss.
    pub is_boss: bool,
    /// Whether this entry is a friendly town NPC.
    pub is_town_npc: bool,
    /// Whether this entry is a critter.
    pub is_critter: bool,
    /// Whether this entry only appears in Hardmode.
    pub is_hardmode: bool,
    /// Rarity stars in `1..=5`.
    pub rarity_stars: u8,
    /// Maximum life.
    pub max_life: i32,
    /// Contact or projectile damage.
    pub damage: i32,
    /// Defense value.
    pub defense: i32,
    /// Knockback resistance as a fraction in `0.0..=1.0`.
    pub kb_resist: f32,
    /// Coin drop value in copper pieces.
    pub coin_value_copper: u64,
    /// Filter tabs this entry belongs to (in addition to its category flags).
    pub filters: Vec<BestiaryFilter>,
    /// Possible item drops.
    pub drops: Vec<BestiaryDropEntry>,
}

impl BestiaryNpcCard {
    /// Current unlock tier derived from this card's kills and category.
    pub fn unlock_tier(&self) -> BestiaryUnlockTier {
        unlock_tier_for_kills(self.kills, self.is_boss || self.is_town_npc)
    }

    /// Display name for the card, hiding locked entries behind `"???"`.
    pub fn display_name(&self) -> &str {
        if self.unlock_tier() == BestiaryUnlockTier::Locked {
            "???"
        } else {
            &self.name
        }
    }

    /// Drops visible at the current unlock tier.
    ///
    /// Below [`BestiaryUnlockTier::DropsKnown`] this is empty. At
    /// [`BestiaryUnlockTier::DropsKnown`] item IDs and names are returned with
    /// no percentage (`None`). At [`BestiaryUnlockTier::FullDetail`] the exact
    /// drop percentage is included (`Some(chance_percent)`).
    pub fn visible_drops(&self) -> Vec<(u16, &str, Option<f32>)> {
        match self.unlock_tier() {
            BestiaryUnlockTier::DropsKnown => self
                .drops
                .iter()
                .map(|drop| (drop.item_id, drop.item_name.as_str(), None))
                .collect(),
            BestiaryUnlockTier::FullDetail => self
                .drops
                .iter()
                .map(|drop| {
                    (
                        drop.item_id,
                        drop.item_name.as_str(),
                        Some(drop.chance_percent),
                    )
                })
                .collect(),
            BestiaryUnlockTier::Locked
            | BestiaryUnlockTier::Encountered
            | BestiaryUnlockTier::BasicStats => Vec::new(),
        }
    }
}

/// Presentation state for the Bestiary panel.
#[derive(Clone, Debug, PartialEq)]
pub struct BestiaryUiState {
    /// Whether the Bestiary panel is open.
    pub open: bool,
    /// All Bestiary cards in the catalog.
    pub entries: Vec<BestiaryNpcCard>,
    /// Case-insensitive search query.
    pub search_query: String,
    /// Active filter tabs, combined with logical AND.
    pub active_filters: Vec<BestiaryFilter>,
    /// Active sort key.
    pub sort_by: BestiarySort,
    /// Whether the active sort is ascending.
    pub sort_ascending: bool,
    /// NPC ID of the card selected for the detail view.
    pub selected_npc_id: Option<u16>,
    /// Top row offset of the scrollable grid.
    pub scroll_row: usize,
    /// Number of columns in the grid (vanilla default: 7).
    pub columns: usize,
    /// Number of rows visible at once (default: 5).
    pub visible_rows: usize,
}

impl Default for BestiaryUiState {
    fn default() -> Self {
        Self {
            open: false,
            entries: Vec::new(),
            search_query: String::new(),
            active_filters: Vec::new(),
            sort_by: BestiarySort::BestiaryId,
            sort_ascending: true,
            selected_npc_id: None,
            scroll_row: 0,
            columns: DEFAULT_BESTIARY_COLUMNS,
            visible_rows: DEFAULT_BESTIARY_VISIBLE_ROWS,
        }
    }
}

impl BestiaryUiState {
    /// Create a closed Bestiary populated with the core vanilla NPC catalog.
    pub fn new_with_vanilla_core() -> Self {
        Self {
            open: false,
            entries: vanilla_bestiary_cards(),
            search_query: String::new(),
            active_filters: Vec::new(),
            sort_by: BestiarySort::BestiaryId,
            sort_ascending: true,
            selected_npc_id: None,
            scroll_row: 0,
            columns: DEFAULT_BESTIARY_COLUMNS,
            visible_rows: DEFAULT_BESTIARY_VISIBLE_ROWS,
        }
    }

    /// Synchronize the recorded kill count for `npc_id`.
    ///
    /// Unknown NPC IDs are ignored. Town NPC talks can be synced as a single
    /// kill so their entries unlock fully.
    pub fn sync_kills(&mut self, npc_id: u16, kills: u32) {
        if let Some(card) = self.entries.iter_mut().find(|card| card.npc_id == npc_id) {
            card.kills = kills;
        }
    }

    /// Number of entries with at least one kill recorded.
    pub fn unlocked_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|card| card.unlock_tier() != BestiaryUnlockTier::Locked)
            .count()
    }

    /// Bestiary completion percentage in `0.0..=100.0`.
    pub fn completion_percent(&self) -> f32 {
        if self.entries.is_empty() {
            return 0.0;
        }
        (self.unlocked_count() as f32 / self.entries.len() as f32) * 100.0
    }

    /// Whether the Universal Pylon is available (100% Bestiary completion).
    pub fn universal_pylon_unlocked(&self) -> bool {
        !self.entries.is_empty()
            && (self.unlocked_count() == self.entries.len() || self.completion_percent() >= 100.0)
    }

    /// Entry indices passing the current search and filters, in sort order.
    pub fn filtered_indices(&self) -> Vec<usize> {
        let query = self.search_query.trim().to_lowercase();
        let required_filters: Vec<BestiaryFilter> = self
            .active_filters
            .iter()
            .copied()
            .filter(|filter| *filter != BestiaryFilter::All)
            .collect();

        let mut indices: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, card)| {
                let matches_search =
                    query.is_empty() || card.name.to_lowercase().contains(query.as_str());
                let matches_filters = required_filters
                    .iter()
                    .all(|filter| card_matches_filter(card, *filter));
                matches_search && matches_filters
            })
            .map(|(index, _)| index)
            .collect();

        let entries = &self.entries;
        indices.sort_by(|&left, &right| {
            let ordering = compare_cards(&entries[left], &entries[right], self.sort_by);
            let ordered = if self.sort_ascending {
                ordering
            } else {
                ordering.reverse()
            };
            ordered.then_with(|| entries[left].bestiary_id.cmp(&entries[right].bestiary_id))
        });
        indices
    }

    /// Entry indices visible in the current grid window.
    ///
    /// The window covers `scroll_row * columns .. (scroll_row + visible_rows) * columns`
    /// of the filtered list, clamped to the number of matching entries.
    pub fn visible_slice(&self) -> Vec<usize> {
        if self.columns == 0 || self.visible_rows == 0 {
            return Vec::new();
        }
        let filtered = self.filtered_indices();
        let start = self.scroll_row.saturating_mul(self.columns);
        if start >= filtered.len() {
            return Vec::new();
        }
        let count = self.visible_rows.saturating_mul(self.columns);
        let end = start.saturating_add(count).min(filtered.len());
        filtered[start..end].to_vec()
    }

    /// The card selected for the detail view, if any.
    pub fn selected_card(&self) -> Option<&BestiaryNpcCard> {
        let selected = self.selected_npc_id?;
        self.entries.iter().find(|card| card.npc_id == selected)
    }

    /// Toggle one filter tab.
    ///
    /// [`BestiaryFilter::All`] clears every active filter. Toggling a filter
    /// resets the grid scroll position to the top row.
    pub fn toggle_filter(&mut self, filter: BestiaryFilter) {
        if filter == BestiaryFilter::All {
            self.active_filters.clear();
        } else if let Some(position) = self
            .active_filters
            .iter()
            .position(|active| *active == filter)
        {
            self.active_filters.remove(position);
        } else {
            self.active_filters.push(filter);
        }
        self.scroll_row = 0;
    }

    /// Select a sort key, toggling direction when the same key is re-selected.
    ///
    /// Switching to a different key starts ascending and resets the scroll
    /// position to the top row.
    pub fn set_sort(&mut self, sort: BestiarySort) {
        if self.sort_by == sort {
            self.sort_ascending = !self.sort_ascending;
        } else {
            self.sort_by = sort;
            self.sort_ascending = true;
        }
        self.scroll_row = 0;
    }

    /// Select the card in a visible grid slot (`0..columns * visible_rows`).
    ///
    /// Out-of-range slots leave the current selection unchanged.
    pub fn select_visible_slot(&mut self, slot: usize) {
        let Some(&entry_index) = self.visible_slice().get(slot) else {
            return;
        };
        self.selected_npc_id = Some(self.entries[entry_index].npc_id);
    }

    /// Scroll the grid by `delta` rows, clamped to the available rows.
    pub fn scroll_by(&mut self, delta: i32) {
        if self.columns == 0 || self.visible_rows == 0 {
            self.scroll_row = 0;
            return;
        }
        let filtered_len = self.filtered_indices().len();
        let total_rows = filtered_len.div_ceil(self.columns);
        let max_row = total_rows.saturating_sub(self.visible_rows);
        let current = i64::try_from(self.scroll_row).unwrap_or(i64::MAX);
        let requested = current.saturating_add(i64::from(delta));
        let max_row_i64 = i64::try_from(max_row).unwrap_or(i64::MAX);
        self.scroll_row = requested.clamp(0, max_row_i64) as usize;
    }
}

/// Whether `card` satisfies one Bestiary filter tab.
fn card_matches_filter(card: &BestiaryNpcCard, filter: BestiaryFilter) -> bool {
    match filter {
        BestiaryFilter::All => true,
        BestiaryFilter::Bosses => card.is_boss || card.filters.contains(&BestiaryFilter::Bosses),
        BestiaryFilter::TownNpcs => {
            card.is_town_npc || card.filters.contains(&BestiaryFilter::TownNpcs)
        }
        BestiaryFilter::Critters => {
            card.is_critter || card.filters.contains(&BestiaryFilter::Critters)
        }
        BestiaryFilter::Hardmode => {
            card.is_hardmode || card.filters.contains(&BestiaryFilter::Hardmode)
        }
        other => card.filters.contains(&other),
    }
}

/// Compare two cards by the selected sort key, ignoring direction.
fn compare_cards(left: &BestiaryNpcCard, right: &BestiaryNpcCard, sort: BestiarySort) -> Ordering {
    match sort {
        BestiarySort::BestiaryId => left.bestiary_id.cmp(&right.bestiary_id),
        BestiarySort::Alphabetical => left
            .name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
            .then_with(|| left.name.cmp(&right.name)),
        BestiarySort::Rarity => left.rarity_stars.cmp(&right.rarity_stars),
        BestiarySort::Attack => left.damage.cmp(&right.damage),
        BestiarySort::Defense => left.defense.cmp(&right.defense),
        BestiarySort::MaxLife => left.max_life.cmp(&right.max_life),
        BestiarySort::Coins => left.coin_value_copper.cmp(&right.coin_value_copper),
        BestiarySort::Kills => left.kills.cmp(&right.kills),
    }
}

fn drop_entry(
    item_id: u16,
    item_name: &str,
    chance_percent: f32,
    min_stack: u16,
    max_stack: u16,
) -> BestiaryDropEntry {
    BestiaryDropEntry {
        item_id,
        item_name: item_name.to_owned(),
        chance_percent,
        min_stack,
        max_stack,
    }
}

fn town_card(
    npc_id: u16,
    name: &str,
    description: &str,
    filters: &[BestiaryFilter],
) -> BestiaryNpcCard {
    BestiaryNpcCard {
        bestiary_id: npc_id,
        npc_id,
        name: name.to_owned(),
        description: description.to_owned(),
        kills: 0,
        is_boss: false,
        is_town_npc: true,
        is_critter: false,
        is_hardmode: false,
        rarity_stars: 2,
        max_life: 250,
        damage: 10,
        defense: 15,
        kb_resist: 0.5,
        coin_value_copper: 0,
        filters: filters.to_vec(),
        drops: Vec::new(),
    }
}

fn critter_card(npc_id: u16, name: &str, description: &str) -> BestiaryNpcCard {
    BestiaryNpcCard {
        bestiary_id: npc_id,
        npc_id,
        name: name.to_owned(),
        description: description.to_owned(),
        kills: 0,
        is_boss: false,
        is_town_npc: false,
        is_critter: true,
        is_hardmode: false,
        rarity_stars: 1,
        max_life: 5,
        damage: 0,
        defense: 0,
        kb_resist: 0.0,
        coin_value_copper: 0,
        filters: vec![
            BestiaryFilter::Surface,
            BestiaryFilter::Forest,
            BestiaryFilter::Critters,
        ],
        drops: Vec::new(),
    }
}

/// Build the core vanilla Terraria v1.4.6.2 Bestiary catalog.
fn vanilla_bestiary_cards() -> Vec<BestiaryNpcCard> {
    vec![
        BestiaryNpcCard {
            bestiary_id: 1,
            npc_id: 1,
            name: "Blue Slime".to_owned(),
            description: "A simple gelatinous creature that bounces toward anything that moves. Its body is made almost entirely of gel.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 1,
            max_life: 25,
            damage: 7,
            defense: 0,
            kb_resist: 0.0,
            coin_value_copper: 2,
            filters: vec![BestiaryFilter::Surface, BestiaryFilter::Forest],
            drops: vec![
                drop_entry(23, "Gel", 100.0, 1, 2),
                drop_entry(1309, "Slime Staff", 0.01, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 2,
            npc_id: 2,
            name: "Demon Eye".to_owned(),
            description: "A disembodied eye that drifts through the night, drawn toward the warmth of living prey.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 1,
            max_life: 60,
            damage: 18,
            defense: 0,
            kb_resist: 0.0,
            coin_value_copper: 4,
            filters: vec![BestiaryFilter::Surface, BestiaryFilter::Forest],
            drops: vec![
                drop_entry(43, "Lens", 33.33, 1, 1),
                drop_entry(536, "Black Lens", 1.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 3,
            npc_id: 3,
            name: "Zombie".to_owned(),
            description: "A shambling townsperson twisted by the night. It trudges forward with outstretched arms.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 1,
            max_life: 45,
            damage: 14,
            defense: 2,
            kb_resist: 0.0,
            coin_value_copper: 3,
            filters: vec![BestiaryFilter::Surface, BestiaryFilter::Forest],
            drops: vec![
                drop_entry(221, "Shackle", 2.0, 1, 1),
                drop_entry(258, "Zombie Arm", 0.4, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 4,
            npc_id: 4,
            name: "Eye of Cthulhu".to_owned(),
            description: "A giant floating eyeball that awakens once the night grows long. It charges with startling speed.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 2800,
            damage: 15,
            defense: 12,
            kb_resist: 1.0,
            coin_value_copper: 300,
            filters: vec![
                BestiaryFilter::Surface,
                BestiaryFilter::Forest,
                BestiaryFilter::Bosses,
            ],
            drops: vec![
                drop_entry(56, "Demonite Ore", 100.0, 30, 87),
                drop_entry(3953, "Binoculars", 2.5, 1, 1),
                drop_entry(1358, "Eye of Cthulhu Trophy", 10.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 6,
            npc_id: 6,
            name: "Eater of Souls".to_owned(),
            description: "A buzzing corruption creature that hounds travelers through the purple chasms.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 1,
            max_life: 60,
            damage: 20,
            defense: 4,
            kb_resist: 0.4,
            coin_value_copper: 5,
            filters: vec![BestiaryFilter::Corruption, BestiaryFilter::Underground],
            drops: vec![drop_entry(68, "Rotten Chunk", 33.33, 1, 1)],
        },
        BestiaryNpcCard {
            bestiary_id: 13,
            npc_id: 13,
            name: "Eater of Worlds".to_owned(),
            description: "A colossal segmented worm that burrows through the Corruption. Severing it only creates more segments.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 5000,
            damage: 30,
            defense: 10,
            kb_resist: 1.0,
            coin_value_copper: 500,
            filters: vec![
                BestiaryFilter::Corruption,
                BestiaryFilter::Underground,
                BestiaryFilter::Bosses,
            ],
            drops: vec![
                drop_entry(56, "Demonite Ore", 100.0, 30, 87),
                drop_entry(86, "Shadow Scale", 100.0, 20, 30),
                drop_entry(3222, "Worm Scarf", 100.0, 1, 1),
            ],
        },
        town_card(
            17,
            "Merchant",
            "A traveling salesman who keeps the basics in stock. He always seems to know when a torch is needed.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Forest],
        ),
        town_card(
            18,
            "Nurse",
            "The town healer, ready to mend wounds for a modest fee. She disapproves of reckless adventuring.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Forest],
        ),
        town_card(
            19,
            "Arms Dealer",
            "A gruff merchant who deals in firearms and ammunition. Business picks up after a few bangs are heard.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Forest],
        ),
        town_card(
            20,
            "Dryad",
            "A living embodiment of nature who sells seeds and cleansing powder. She senses the world's corruption.",
            &[
                BestiaryFilter::TownNpcs,
                BestiaryFilter::Forest,
                BestiaryFilter::Jungle,
            ],
        ),
        BestiaryNpcCard {
            bestiary_id: 21,
            npc_id: 21,
            name: "Skeleton".to_owned(),
            description: "Animated bones that patrol the dungeon corridors with rusted weapons in hand.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 1,
            max_life: 60,
            damage: 20,
            defense: 4,
            kb_resist: 0.5,
            coin_value_copper: 8,
            filters: vec![BestiaryFilter::Dungeon, BestiaryFilter::Cavern],
            drops: vec![drop_entry(154, "Bone", 100.0, 1, 3)],
        },
        town_card(
            22,
            "Guide",
            "A helpful soul who offers crafting advice and knows a thing or two about surviving this world.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Forest],
        ),
        BestiaryNpcCard {
            bestiary_id: 24,
            npc_id: 24,
            name: "Fire Imp".to_owned(),
            description: "A mischievous underling of the Underworld that hurls bolts of fire from a distance.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 2,
            max_life: 70,
            damage: 30,
            defense: 12,
            kb_resist: 0.5,
            coin_value_copper: 50,
            filters: vec![BestiaryFilter::Underworld],
            drops: vec![drop_entry(173, "Obsidian", 100.0, 1, 3)],
        },
        BestiaryNpcCard {
            bestiary_id: 35,
            npc_id: 35,
            name: "Skeletron".to_owned(),
            description: "An enormous cursed skull that guards the dungeon entrance. Its arms strike with bone-rattling force.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 4400,
            damage: 32,
            defense: 14,
            kb_resist: 1.0,
            coin_value_copper: 5000,
            filters: vec![BestiaryFilter::Dungeon, BestiaryFilter::Bosses],
            drops: vec![
                drop_entry(1332, "Book of Skulls", 10.5, 1, 1),
                drop_entry(1333, "Skeletron Hand", 100.0, 1, 1),
                drop_entry(3245, "Bone Glove", 100.0, 1, 1),
            ],
        },
        town_card(
            38,
            "Demolitionist",
            "A short-tempered dwarf who loves explosives and the smell of smoke. Keep him away from the fuse box.",
            &[BestiaryFilter::TownNpcs],
        ),
        BestiaryNpcCard {
            bestiary_id: 45,
            npc_id: 45,
            name: "Tim".to_owned(),
            description: "A reclusive wizard who lurks in the caverns. He rarely appears, and never without a fight.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 3,
            max_life: 200,
            damage: 35,
            defense: 10,
            kb_resist: 0.4,
            coin_value_copper: 1200,
            filters: vec![BestiaryFilter::Cavern],
            drops: vec![drop_entry(238, "Wizard Hat", 100.0, 1, 1)],
        },
        critter_card(
            46,
            "Bunny",
            "A skittish little ball of fur that hops across the grass. It flees at the first sign of trouble.",
        ),
        BestiaryNpcCard {
            bestiary_id: 50,
            npc_id: 50,
            name: "King Slime".to_owned(),
            description: "A colossal slime formed from the absorbed remains of countless smaller slimes. It hops with earth-shaking force.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 2000,
            damage: 40,
            defense: 10,
            kb_resist: 1.0,
            coin_value_copper: 200,
            filters: vec![
                BestiaryFilter::Surface,
                BestiaryFilter::Forest,
                BestiaryFilter::Bosses,
                BestiaryFilter::Events,
            ],
            drops: vec![
                drop_entry(2493, "Slimy Saddle", 25.0, 1, 1),
                drop_entry(2585, "Slime Hook", 33.33, 1, 1),
                drop_entry(3090, "Royal Gel", 100.0, 1, 1),
                drop_entry(1309, "Slime Staff", 1.0, 1, 1),
            ],
        },
        town_card(
            54,
            "Clothier",
            "An elderly tailor with a dark past and a macabre sense of style. He keeps a bone-chilling secret.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Dungeon],
        ),
        BestiaryNpcCard {
            bestiary_id: 62,
            npc_id: 62,
            name: "Demon".to_owned(),
            description: "A winged fiend from the Underworld that lobs scythes of dark energy at its foes.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 2,
            max_life: 100,
            damage: 30,
            defense: 8,
            kb_resist: 0.6,
            coin_value_copper: 100,
            filters: vec![BestiaryFilter::Underworld],
            drops: vec![drop_entry(114, "Demon Scythe", 2.0, 1, 1)],
        },
        critter_card(
            74,
            "Bird",
            "A common songbird that flutters away at the slightest sound. Its feathers are surprisingly soft.",
        ),
        BestiaryNpcCard {
            bestiary_id: 82,
            npc_id: 82,
            name: "Wraith".to_owned(),
            description: "A restless spirit that drifts across the night surface after Hardmode begins.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 2,
            max_life: 180,
            damage: 50,
            defense: 10,
            kb_resist: 0.5,
            coin_value_copper: 500,
            filters: vec![BestiaryFilter::Surface, BestiaryFilter::Hardmode],
            drops: vec![drop_entry(520, "Soul of Night", 20.0, 1, 2)],
        },
        town_card(
            107,
            "Goblin Tinkerer",
            "A brilliant goblin mechanic who can reforge equipment for a price. He was bound in the caverns until freed.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Cavern],
        ),
        BestiaryNpcCard {
            bestiary_id: 110,
            npc_id: 110,
            name: "Mimic".to_owned(),
            description: "A treasure chest with teeth. It waits motionless until a greedy adventurer draws near.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 3,
            max_life: 500,
            damage: 40,
            defense: 30,
            kb_resist: 0.8,
            coin_value_copper: 30000,
            filters: vec![
                BestiaryFilter::Underground,
                BestiaryFilter::Cavern,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![drop_entry(498, "Dual Hook", 100.0, 1, 1)],
        },
        BestiaryNpcCard {
            bestiary_id: 113,
            npc_id: 113,
            name: "Wall of Flesh".to_owned(),
            description: "A towering wall of flesh that sweeps across the Underworld. Defeating it unleashes Hardmode.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 5,
            max_life: 8000,
            damage: 50,
            defense: 12,
            kb_resist: 1.0,
            coin_value_copper: 10000,
            filters: vec![BestiaryFilter::Underworld, BestiaryFilter::Bosses],
            drops: vec![
                drop_entry(367, "Pwnhammer", 100.0, 1, 1),
                drop_entry(116, "Breaker Blade", 16.67, 1, 1),
                drop_entry(580, "Warrior Emblem", 25.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 120,
            npc_id: 120,
            name: "Chaos Elemental".to_owned(),
            description: "A flickering creature native to the Underground Hallow that blinks through space unpredictably.".to_owned(),
            kills: 0,
            is_boss: false,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 3,
            max_life: 400,
            damage: 40,
            defense: 10,
            kb_resist: 0.5,
            coin_value_copper: 1000,
            filters: vec![
                BestiaryFilter::Hallow,
                BestiaryFilter::Underground,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(1326, "Rod of Discord", 0.2, 1, 1),
                drop_entry(501, "Soul of Light", 20.0, 1, 2),
            ],
        },
        town_card(
            124,
            "Mechanic",
            "A resourceful engineer who sells wiring tools and traps. She was locked away in the dungeon for years.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Dungeon],
        ),
        BestiaryNpcCard {
            bestiary_id: 125,
            npc_id: 125,
            name: "Retinazer".to_owned(),
            description: "The laser-firing half of the Twins. It hovers at range and rains precise beams on its target.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 20000,
            damage: 40,
            defense: 10,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![BestiaryFilter::Bosses, BestiaryFilter::Hardmode],
            drops: vec![
                drop_entry(1225, "Hallowed Bar", 100.0, 15, 30),
                drop_entry(548, "Soul of Sight", 100.0, 20, 40),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 126,
            npc_id: 126,
            name: "Spazmatism".to_owned(),
            description: "The cursed-flame half of the Twins. It lunges close and exhales roaring green fire.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 20000,
            damage: 45,
            defense: 10,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![BestiaryFilter::Bosses, BestiaryFilter::Hardmode],
            drops: vec![
                drop_entry(1225, "Hallowed Bar", 100.0, 15, 30),
                drop_entry(548, "Soul of Sight", 100.0, 20, 40),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 127,
            npc_id: 127,
            name: "Skeletron Prime".to_owned(),
            description: "A mechanical reconstruction of Skeletron armed with a spinning saw, a bomb-launching arm, and a laser.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 28000,
            damage: 50,
            defense: 24,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![BestiaryFilter::Bosses, BestiaryFilter::Hardmode],
            drops: vec![
                drop_entry(1225, "Hallowed Bar", 100.0, 15, 30),
                drop_entry(547, "Soul of Fright", 100.0, 20, 40),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 134,
            npc_id: 134,
            name: "Destroyer".to_owned(),
            description: "A colossal mechanical worm that tunnels through the ground and launches probing lasers.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 80000,
            damage: 55,
            defense: 0,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![BestiaryFilter::Bosses, BestiaryFilter::Hardmode],
            drops: vec![
                drop_entry(1225, "Hallowed Bar", 100.0, 15, 30),
                drop_entry(546, "Soul of Might", 100.0, 20, 40),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 222,
            npc_id: 222,
            name: "Queen Bee".to_owned(),
            description: "The fierce ruler of the underground jungle hives. She charges with a massive stinger and summons her brood.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 3400,
            damage: 30,
            defense: 8,
            kb_resist: 1.0,
            coin_value_copper: 1000,
            filters: vec![
                BestiaryFilter::Jungle,
                BestiaryFilter::Underground,
                BestiaryFilter::Bosses,
            ],
            drops: vec![
                drop_entry(1128, "Bee Wax", 100.0, 16, 26),
                drop_entry(1129, "Honey Comb", 100.0, 1, 1),
                drop_entry(3336, "Hive Pack", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 245,
            npc_id: 245,
            name: "Golem".to_owned(),
            description: "A massive stone guardian built by the Lihzahrd to protect their temple. Its fists and laser eye are deadly.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 16000,
            damage: 70,
            defense: 26,
            kb_resist: 1.0,
            coin_value_copper: 200000,
            filters: vec![
                BestiaryFilter::Temple,
                BestiaryFilter::Jungle,
                BestiaryFilter::Cavern,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(1295, "Picksaw", 12.5, 1, 1),
                drop_entry(1248, "Beetle Husk", 100.0, 4, 8),
                drop_entry(3339, "Shiny Stone", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 262,
            npc_id: 262,
            name: "Plantera".to_owned(),
            description: "A colossal carnivorous plant dormant beneath the jungle. Destroying its bulb provokes a furious bloom.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 30000,
            damage: 50,
            defense: 14,
            kb_resist: 1.0,
            coin_value_copper: 150000,
            filters: vec![
                BestiaryFilter::Jungle,
                BestiaryFilter::Underground,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(1145, "Temple Key", 100.0, 1, 1),
                drop_entry(3338, "Spore Sac", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 266,
            npc_id: 266,
            name: "Brain of Cthulhu".to_owned(),
            description: "A pulsating mass of crimson flesh protected by a swarm of creeping eyes. It illusions and charges its prey.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: false,
            rarity_stars: 4,
            max_life: 1250,
            damage: 30,
            defense: 14,
            kb_resist: 1.0,
            coin_value_copper: 500,
            filters: vec![
                BestiaryFilter::Crimson,
                BestiaryFilter::Underground,
                BestiaryFilter::Bosses,
            ],
            drops: vec![
                drop_entry(880, "Crimtane Ore", 100.0, 30, 87),
                drop_entry(133, "Tissue Sample", 100.0, 20, 30),
                drop_entry(3223, "Brain of Confusion", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 327,
            npc_id: 327,
            name: "Pumpking".to_owned(),
            description: "A towering spectral monarch who reigns over the Pumpkin Moon. He swings a blazing blade and hurls flaming gourds.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 22000,
            damage: 100,
            defense: 40,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![
                BestiaryFilter::Events,
                BestiaryFilter::Hardmode,
                BestiaryFilter::Bosses,
            ],
            drops: vec![drop_entry(1826, "The Horseman's Blade", 1.79, 1, 1)],
        },
        BestiaryNpcCard {
            bestiary_id: 344,
            npc_id: 344,
            name: "Everscream".to_owned(),
            description: "A living evergreen that terrorizes the Frost Moon. It pelts intruders with razor-sharp ornaments.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 18000,
            damage: 90,
            defense: 38,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![
                BestiaryFilter::Events,
                BestiaryFilter::Hardmode,
                BestiaryFilter::Bosses,
            ],
            drops: vec![drop_entry(1928, "Christmas Tree Sword", 1.79, 1, 1)],
        },
        town_card(
            369,
            "Angler",
            "A bratty young fisherman with a knack for finding rare bait and quest fish. He rewards persistence.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Ocean],
        ),
        BestiaryNpcCard {
            bestiary_id: 370,
            npc_id: 370,
            name: "Duke Fishron".to_owned(),
            description: "A mutated creature of the sea that rises when a Truffle Worm is offered. He charges, spits bubbles, and summons sharkrons.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 50000,
            damage: 100,
            defense: 50,
            kb_resist: 1.0,
            coin_value_copper: 300000,
            filters: vec![
                BestiaryFilter::Ocean,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(1122, "Flairon", 20.0, 1, 1),
                drop_entry(3360, "Shrimpy Truffle", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 398,
            npc_id: 398,
            name: "Moon Lord Core".to_owned(),
            description: "The exposed heart of the Moon Lord. Its true eye and devastating beams threaten the entire world.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 145000,
            damage: 150,
            defense: 50,
            kb_resist: 1.0,
            coin_value_copper: 1000000,
            filters: vec![BestiaryFilter::Bosses, BestiaryFilter::Hardmode],
            drops: vec![
                drop_entry(3065, "Meowmere", 22.22, 1, 1),
                drop_entry(1553, "SDMG", 22.22, 1, 1),
                drop_entry(3384, "Portal Gun", 22.22, 1, 1),
                drop_entry(3460, "Luminite", 100.0, 70, 100),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 439,
            npc_id: 439,
            name: "Lunatic Cultist".to_owned(),
            description: "The masked leader of the cult devoted to the Moon Lord. He teleports and assaults foes with arcane copies and dragon phantoms.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 32000,
            damage: 50,
            defense: 30,
            kb_resist: 1.0,
            coin_value_copper: 400000,
            filters: vec![
                BestiaryFilter::Dungeon,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![drop_entry(3544, "Ancient Manipulator", 100.0, 1, 1)],
        },
        town_card(
            633,
            "Zoologist",
            "A passionate animal lover who collects critters and sells their gear. She warms up as the Bestiary grows.",
            &[BestiaryFilter::TownNpcs, BestiaryFilter::Forest],
        ),
        BestiaryNpcCard {
            bestiary_id: 636,
            npc_id: 636,
            name: "Empress of Light".to_owned(),
            description: "A radiant ruler of the Hallow who tests challengers with shimmering sword patterns. Defeating her by day yields a special prize.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 60000,
            damage: 120,
            defense: 40,
            kb_resist: 1.0,
            coin_value_copper: 500000,
            filters: vec![
                BestiaryFilter::Hallow,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(4952, "Terraprisma", 100.0, 1, 1),
                drop_entry(4983, "Soaring Insignia", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 657,
            npc_id: 657,
            name: "Queen Slime".to_owned(),
            description: "A crystalline slime monarch summoned in the Hallow. She leaps high and calls down empowered slimes.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 5,
            max_life: 18000,
            damage: 60,
            defense: 20,
            kb_resist: 1.0,
            coin_value_copper: 300000,
            filters: vec![
                BestiaryFilter::Hallow,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(4986, "Gelatinous Pillion", 25.0, 1, 1),
                drop_entry(4985, "Volatile Gelatin", 100.0, 1, 1),
            ],
        },
        BestiaryNpcCard {
            bestiary_id: 668,
            npc_id: 668,
            name: "Deerclops".to_owned(),
            description: "A towering horned beast that stalks the snowy wastes. Its icy breath and crushing charge can catch anyone off guard.".to_owned(),
            kills: 0,
            is_boss: true,
            is_town_npc: false,
            is_critter: false,
            is_hardmode: true,
            rarity_stars: 4,
            max_life: 7000,
            damage: 30,
            defense: 10,
            kb_resist: 1.0,
            coin_value_copper: 100000,
            filters: vec![
                BestiaryFilter::Snow,
                BestiaryFilter::Surface,
                BestiaryFilter::Bosses,
                BestiaryFilter::Hardmode,
            ],
            drops: vec![
                drop_entry(5111, "Eyebrella", 33.33, 1, 1),
                drop_entry(5112, "Lucy the Axe", 33.33, 1, 1),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_by_id(state: &BestiaryUiState, npc_id: u16) -> &BestiaryNpcCard {
        state
            .entries
            .iter()
            .find(|card| card.npc_id == npc_id)
            .expect("card exists in vanilla core")
    }

    fn numeric_sort_key(card: &BestiaryNpcCard, sort: BestiarySort) -> i128 {
        match sort {
            BestiarySort::BestiaryId => i128::from(card.bestiary_id),
            BestiarySort::Rarity => i128::from(card.rarity_stars),
            BestiarySort::Attack => i128::from(card.damage),
            BestiarySort::Defense => i128::from(card.defense),
            BestiarySort::MaxLife => i128::from(card.max_life),
            BestiarySort::Coins => i128::from(card.coin_value_copper),
            BestiarySort::Kills => i128::from(card.kills),
            BestiarySort::Alphabetical => 0,
        }
    }

    #[test]
    fn unlock_tier_thresholds_match_vanilla() {
        let cases = [
            (0, BestiaryUnlockTier::Locked),
            (1, BestiaryUnlockTier::Encountered),
            (9, BestiaryUnlockTier::Encountered),
            (10, BestiaryUnlockTier::BasicStats),
            (24, BestiaryUnlockTier::BasicStats),
            (25, BestiaryUnlockTier::DropsKnown),
            (49, BestiaryUnlockTier::DropsKnown),
            (50, BestiaryUnlockTier::FullDetail),
            (u32::MAX, BestiaryUnlockTier::FullDetail),
        ];
        for (kills, expected) in cases {
            assert_eq!(
                unlock_tier_for_kills(kills, false),
                expected,
                "kills={kills}"
            );
        }
    }

    #[test]
    fn bosses_and_town_npcs_unlock_full_on_first_contact() {
        assert_eq!(unlock_tier_for_kills(0, true), BestiaryUnlockTier::Locked);
        assert_eq!(
            unlock_tier_for_kills(1, true),
            BestiaryUnlockTier::FullDetail
        );
        assert_eq!(
            unlock_tier_for_kills(2, true),
            BestiaryUnlockTier::FullDetail
        );

        let mut state = BestiaryUiState::new_with_vanilla_core();
        state.sync_kills(50, 1); // King Slime
        assert_eq!(
            card_by_id(&state, 50).unlock_tier(),
            BestiaryUnlockTier::FullDetail
        );
        state.sync_kills(22, 1); // Guide
        assert_eq!(
            card_by_id(&state, 22).unlock_tier(),
            BestiaryUnlockTier::FullDetail
        );
        assert_eq!(card_by_id(&state, 22).display_name(), "Guide");

        state.sync_kills(1, 1); // Blue Slime is not a boss/town entry.
        assert_eq!(
            card_by_id(&state, 1).unlock_tier(),
            BestiaryUnlockTier::Encountered
        );
    }

    #[test]
    fn display_name_hides_locked_entries() {
        let state = BestiaryUiState::new_with_vanilla_core();
        assert!(
            state
                .entries
                .iter()
                .all(|card| card.display_name() == "???")
        );
        assert_eq!(
            card_by_id(&state, 1).unlock_tier(),
            BestiaryUnlockTier::Locked
        );

        let mut state = state;
        state.sync_kills(1, 1);
        assert_eq!(card_by_id(&state, 1).display_name(), "Blue Slime");
        state.sync_kills(1, 0);
        assert_eq!(card_by_id(&state, 1).display_name(), "???");
    }

    #[test]
    fn visible_drops_are_gated_by_tier() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let index = state
            .entries
            .iter()
            .position(|card| card.npc_id == 1)
            .expect("Blue Slime exists");
        let card = &mut state.entries[index];
        assert_eq!(card.drops.len(), 2);

        for kills in [0, 1, 10, 24] {
            card.kills = kills;
            assert!(
                card.visible_drops().is_empty(),
                "kills={kills} must not reveal drops"
            );
        }

        card.kills = 25;
        let drops = card.visible_drops();
        assert_eq!(drops.len(), 2);
        assert_eq!(drops[0].0, 23);
        assert_eq!(drops[0].1, "Gel");
        assert_eq!(drops[0].2, None);
        assert_eq!(drops[1].1, "Slime Staff");
        assert_eq!(drops[1].2, None);

        card.kills = 50;
        let drops = card.visible_drops();
        assert_eq!(drops.len(), 2);
        assert_eq!(drops[0].0, 23);
        assert_eq!(drops[0].2, Some(100.0));
        assert_eq!(drops[1].0, 1309);
        assert_eq!(drops[1].2, Some(0.01));

        // Bosses reveal percentages on the first kill.
        let boss_index = state
            .entries
            .iter()
            .position(|card| card.npc_id == 4)
            .expect("Eye of Cthulhu exists");
        state.entries[boss_index].kills = 1;
        let boss_drops = state.entries[boss_index].visible_drops();
        assert!(!boss_drops.is_empty());
        assert!(boss_drops.iter().all(|(_, _, chance)| chance.is_some()));
        assert_eq!(boss_drops[0].1, "Demonite Ore");
        assert_eq!(boss_drops[0].2, Some(100.0));
    }

    #[test]
    fn vanilla_core_contains_expected_iconic_npcs() {
        let state = BestiaryUiState::new_with_vanilla_core();
        assert!(state.entries.len() >= 30);
        assert_eq!(state.columns, 7);
        assert_eq!(state.visible_rows, 5);
        assert!(!state.open);

        let expected = [
            (1, "Blue Slime"),
            (4, "Eye of Cthulhu"),
            (13, "Eater of Worlds"),
            (17, "Merchant"),
            (22, "Guide"),
            (35, "Skeletron"),
            (50, "King Slime"),
            (107, "Goblin Tinkerer"),
            (110, "Mimic"),
            (113, "Wall of Flesh"),
            (125, "Retinazer"),
            (126, "Spazmatism"),
            (127, "Skeletron Prime"),
            (134, "Destroyer"),
            (245, "Golem"),
            (262, "Plantera"),
            (369, "Angler"),
            (370, "Duke Fishron"),
            (398, "Moon Lord Core"),
            (439, "Lunatic Cultist"),
            (633, "Zoologist"),
            (636, "Empress of Light"),
            (657, "Queen Slime"),
            (668, "Deerclops"),
        ];
        for (npc_id, name) in expected {
            assert_eq!(card_by_id(&state, npc_id).name, name);
        }

        let unique_ids = state
            .entries
            .iter()
            .map(|card| card.npc_id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique_ids.len(), state.entries.len());
        assert!(
            state
                .entries
                .iter()
                .all(|card| (1..=5).contains(&card.rarity_stars))
        );
    }

    #[test]
    fn search_is_case_insensitive_and_trims_whitespace() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let total = state.entries.len();

        state.search_query = "  SLIME  ".to_owned();
        let names: Vec<&str> = state
            .filtered_indices()
            .into_iter()
            .map(|index| state.entries[index].name.as_str())
            .collect();
        assert!(names.contains(&"Blue Slime"));
        assert!(names.contains(&"King Slime"));
        assert!(names.contains(&"Queen Slime"));
        assert!(!names.contains(&"Zombie"));

        state.search_query = "gUiDe".to_owned();
        let filtered = state.filtered_indices();
        assert_eq!(filtered.len(), 1);
        assert_eq!(state.entries[filtered[0]].npc_id, 22);

        state.search_query = "no-such-creature".to_owned();
        assert!(state.filtered_indices().is_empty());

        state.search_query = "   ".to_owned();
        assert_eq!(state.filtered_indices().len(), total);
    }

    #[test]
    fn filters_toggle_and_match_category_flags() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let total = state.filtered_indices().len();

        state.toggle_filter(BestiaryFilter::Bosses);
        assert_eq!(state.active_filters, vec![BestiaryFilter::Bosses]);
        let boss_indices = state.filtered_indices();
        assert!(!boss_indices.is_empty());
        assert!(boss_indices.len() < total);
        assert!(
            boss_indices
                .iter()
                .all(|&index| state.entries[index].is_boss)
        );

        state.toggle_filter(BestiaryFilter::Bosses);
        assert!(state.active_filters.is_empty());
        assert_eq!(state.filtered_indices().len(), total);

        state.toggle_filter(BestiaryFilter::Critters);
        let critter_names: Vec<&str> = state
            .filtered_indices()
            .into_iter()
            .map(|index| state.entries[index].name.as_str())
            .collect();
        assert_eq!(critter_names, vec!["Bunny", "Bird"]);

        state.toggle_filter(BestiaryFilter::All);
        assert!(state.active_filters.is_empty());
        assert_eq!(state.filtered_indices().len(), total);

        state.toggle_filter(BestiaryFilter::Hardmode);
        assert!(
            state
                .filtered_indices()
                .iter()
                .all(|&index| state.entries[index].is_hardmode)
        );

        state.toggle_filter(BestiaryFilter::Events);
        let events = state.filtered_indices();
        assert!(!events.is_empty());
        assert!(events.iter().all(|&index| {
            let card = &state.entries[index];
            card.is_hardmode && card.filters.contains(&BestiaryFilter::Events)
        }));
    }

    #[test]
    fn multiple_filters_combine_with_and_semantics() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        state.toggle_filter(BestiaryFilter::TownNpcs);
        state.toggle_filter(BestiaryFilter::Ocean);
        let filtered = state.filtered_indices();
        assert_eq!(filtered.len(), 1);
        assert_eq!(state.entries[filtered[0]].npc_id, 369);

        state.toggle_filter(BestiaryFilter::All);
        state.toggle_filter(BestiaryFilter::Bosses);
        state.toggle_filter(BestiaryFilter::Hardmode);
        let bosses = state.filtered_indices();
        assert!(!bosses.is_empty());
        assert!(bosses.iter().all(|&index| {
            let card = &state.entries[index];
            card.is_boss && card.is_hardmode
        }));

        // Search composes with active filters.
        state.toggle_filter(BestiaryFilter::All);
        state.search_query = "slime".to_owned();
        state.toggle_filter(BestiaryFilter::Bosses);
        let names: Vec<&str> = state
            .filtered_indices()
            .into_iter()
            .map(|index| state.entries[index].name.as_str())
            .collect();
        assert!(names.contains(&"King Slime"));
        assert!(names.contains(&"Queen Slime"));
        assert!(!names.contains(&"Blue Slime"));
    }

    #[test]
    fn filter_coverage_for_biomes_and_layers() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let expected_present = [
            BestiaryFilter::Surface,
            BestiaryFilter::Underground,
            BestiaryFilter::Cavern,
            BestiaryFilter::Forest,
            BestiaryFilter::Snow,
            BestiaryFilter::Jungle,
            BestiaryFilter::Ocean,
            BestiaryFilter::Corruption,
            BestiaryFilter::Crimson,
            BestiaryFilter::Hallow,
            BestiaryFilter::Underworld,
            BestiaryFilter::Dungeon,
            BestiaryFilter::Temple,
            BestiaryFilter::Bosses,
            BestiaryFilter::TownNpcs,
            BestiaryFilter::Critters,
            BestiaryFilter::Events,
            BestiaryFilter::Hardmode,
        ];
        for filter in expected_present {
            state.active_filters.clear();
            state.toggle_filter(filter);
            assert!(
                !state.filtered_indices().is_empty(),
                "filter {filter:?} should match at least one core entry"
            );
        }

        state.toggle_filter(BestiaryFilter::All);
        state.toggle_filter(BestiaryFilter::Desert);
        assert!(state.filtered_indices().is_empty());
    }

    #[test]
    fn sorting_is_monotonic_for_every_key_and_direction() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        state.sync_kills(1, 5);
        state.sync_kills(3, 20);
        state.sync_kills(4, 1);
        state.sync_kills(22, 1);

        state.set_sort(BestiarySort::Alphabetical);
        assert!(state.sort_ascending);
        let asc = state.filtered_indices();
        for pair in asc.windows(2) {
            let left = state.entries[pair[0]].name.to_ascii_lowercase();
            let right = state.entries[pair[1]].name.to_ascii_lowercase();
            assert!(left <= right, "{left} should sort before {right}");
        }
        state.set_sort(BestiarySort::Alphabetical);
        assert!(!state.sort_ascending);
        let desc = state.filtered_indices();
        for pair in desc.windows(2) {
            let left = state.entries[pair[0]].name.to_ascii_lowercase();
            let right = state.entries[pair[1]].name.to_ascii_lowercase();
            assert!(left >= right, "{left} should sort after {right}");
        }

        let numeric_sorts = [
            BestiarySort::BestiaryId,
            BestiarySort::Rarity,
            BestiarySort::Attack,
            BestiarySort::Defense,
            BestiarySort::MaxLife,
            BestiarySort::Coins,
            BestiarySort::Kills,
        ];
        for sort in numeric_sorts {
            state.set_sort(sort);
            assert_eq!(state.sort_by, sort);
            assert!(state.sort_ascending, "{sort:?} starts ascending");
            let asc_keys: Vec<i128> = state
                .filtered_indices()
                .into_iter()
                .map(|index| numeric_sort_key(&state.entries[index], sort))
                .collect();
            assert!(
                asc_keys.windows(2).all(|pair| pair[0] <= pair[1]),
                "{sort:?} ascending order violated"
            );

            state.set_sort(sort);
            assert!(!state.sort_ascending, "{sort:?} toggles to descending");
            let desc_keys: Vec<i128> = state
                .filtered_indices()
                .into_iter()
                .map(|index| numeric_sort_key(&state.entries[index], sort))
                .collect();
            assert!(
                desc_keys.windows(2).all(|pair| pair[0] >= pair[1]),
                "{sort:?} descending order violated"
            );
        }

        // Switching to a fresh sort key starts ascending again.
        state.set_sort(BestiarySort::Attack);
        assert!(state.sort_ascending);
    }

    #[test]
    fn scroll_bounds_and_visible_slice_window() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let all = state.filtered_indices();
        let total = all.len();
        assert!(total > state.columns * state.visible_rows);

        let first = state.visible_slice();
        assert_eq!(first.len(), state.columns * state.visible_rows);
        assert_eq!(first, all[..first.len()].to_vec());

        state.scroll_by(1);
        assert_eq!(state.scroll_row, 1);
        let shifted = state.visible_slice();
        let start = state.columns;
        assert_eq!(
            shifted,
            all[start..start + state.columns * state.visible_rows].to_vec()
        );

        state.scroll_by(1000);
        let total_rows = total.div_ceil(state.columns);
        let max_row = total_rows - state.visible_rows;
        assert_eq!(state.scroll_row, max_row);
        let last = state.visible_slice();
        assert_eq!(last.len(), total - max_row * state.columns);
        assert_eq!(last.last(), Some(&all[total - 1]));

        state.scroll_by(-1000);
        assert_eq!(state.scroll_row, 0);
        assert_eq!(
            state.visible_slice().len(),
            state.columns * state.visible_rows
        );

        // A narrow result set cannot scroll beyond row zero.
        state.toggle_filter(BestiaryFilter::Critters);
        assert_eq!(state.scroll_row, 0);
        state.scroll_by(10);
        assert_eq!(state.scroll_row, 0);
        assert_eq!(state.visible_slice().len(), 2);

        // Scroll position resets when filters or sorts change.
        state.toggle_filter(BestiaryFilter::All);
        state.scroll_by(2);
        assert_eq!(state.scroll_row, 2);
        state.set_sort(BestiarySort::Attack);
        assert_eq!(state.scroll_row, 0);
    }

    #[test]
    fn visible_slice_handles_degenerate_grids() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        state.columns = 0;
        assert!(state.visible_slice().is_empty());
        state.scroll_by(3);
        assert_eq!(state.scroll_row, 0);

        let mut state = BestiaryUiState::new_with_vanilla_core();
        state.visible_rows = 0;
        assert!(state.visible_slice().is_empty());
        state.scroll_by(3);
        assert_eq!(state.scroll_row, 0);
    }

    #[test]
    fn completion_and_universal_pylon_track_unlocked_entries() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let total = state.entries.len();
        assert_eq!(state.unlocked_count(), 0);
        assert_eq!(state.completion_percent(), 0.0);
        assert!(!state.universal_pylon_unlocked());

        state.sync_kills(1, 1);
        assert_eq!(state.unlocked_count(), 1);
        let expected = 100.0 / total as f32;
        assert!((state.completion_percent() - expected).abs() < 1e-4);
        assert!(!state.universal_pylon_unlocked());

        for card in &mut state.entries {
            card.kills = if card.is_boss || card.is_town_npc {
                1
            } else {
                50
            };
        }
        assert_eq!(state.unlocked_count(), total);
        assert!((state.completion_percent() - 100.0).abs() < 1e-4);
        assert!(state.universal_pylon_unlocked());

        let empty = BestiaryUiState::default();
        assert_eq!(empty.columns, DEFAULT_BESTIARY_COLUMNS);
        assert_eq!(empty.visible_rows, DEFAULT_BESTIARY_VISIBLE_ROWS);
        assert_eq!(empty.completion_percent(), 0.0);
        assert!(!empty.universal_pylon_unlocked());
    }

    #[test]
    fn selecting_visible_slots_and_unknown_syncs() {
        let mut state = BestiaryUiState::new_with_vanilla_core();
        let visible = state.visible_slice();
        let expected_first = state.entries[visible[0]].npc_id;

        state.select_visible_slot(0);
        assert_eq!(state.selected_npc_id, Some(expected_first));
        assert_eq!(
            state.selected_card().map(|card| card.npc_id),
            Some(expected_first)
        );

        let expected_second = state.entries[visible[1]].npc_id;
        state.select_visible_slot(1);
        assert_eq!(state.selected_npc_id, Some(expected_second));

        // Out-of-range slots are ignored rather than panicking.
        state.select_visible_slot(usize::MAX);
        assert_eq!(state.selected_npc_id, Some(expected_second));

        // Unknown NPC IDs do not modify the catalog.
        let before = state.clone();
        state.sync_kills(65_535, 999);
        assert_eq!(state.entries, before.entries);
        assert_eq!(state.unlocked_count(), before.unlocked_count());

        state.selected_npc_id = Some(65_535);
        assert!(state.selected_card().is_none());
    }
}
