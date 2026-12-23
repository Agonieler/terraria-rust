//! Vanilla Bestiary kill tracker, enemy banners, and Journey Mode research/duplication.
//!
//! Targets Terraria 1.4.6.2 (release 329). Everything is deterministic and
//! `no_std` compatible; callers supply explicit IDs, counts, and categories.

use alloc::collections::BTreeMap;
use tr_core::{ItemId, NpcId};

/// Progressive Bestiary unlock stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BestiaryUnlockTier {
    /// No kill or chat recorded yet.
    None,
    /// 1 kill: portrait and name are displayed.
    Portrait,
    /// 10 kills: stats and lore biography are displayed.
    Stats,
    /// 25 kills: item drops list is displayed.
    Drops,
    /// 50 kills: exact drop rates are displayed.
    ExactDropRates,
    /// Bosses, critters, and town NPCs are fully unlocked on first contact/chat.
    Complete,
}

impl BestiaryUnlockTier {
    /// Return the tier reached for a standard enemy with `kills` defeats.
    pub const fn for_standard_kills(kills: u32) -> Self {
        if kills >= 50 {
            Self::ExactDropRates
        } else if kills >= 25 {
            Self::Drops
        } else if kills >= 10 {
            Self::Stats
        } else if kills >= 1 {
            Self::Portrait
        } else {
            Self::None
        }
    }

    /// Whether the entry counts as discovered for completion percentage.
    pub const fn is_discovered(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether the entry is fully complete (special entries or all milestones).
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Complete)
    }
}

/// Per-enemy Bestiary progression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BestiaryEntry {
    /// Total recorded kills (or 0 for town NPC chat-only entries).
    pub kills: u32,
    /// Highest unlock tier reached.
    pub tier: BestiaryUnlockTier,
}

/// Bestiary progression across all NPC entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BestiaryState {
    entries: BTreeMap<NpcId, BestiaryEntry>,
}

impl BestiaryState {
    /// Create an empty Bestiary tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a defeat of `npc_id`.
    ///
    /// Standard enemies advance through 1/10/25/50 kill milestones. Bosses,
    /// critters, and other special entries unlock completely on the first kill.
    /// Returns the resulting unlock tier.
    pub fn register_kill(&mut self, npc_id: NpcId, is_boss_or_special: bool) -> BestiaryUnlockTier {
        let entry = self.entries.entry(npc_id).or_insert(BestiaryEntry {
            kills: 0,
            tier: BestiaryUnlockTier::None,
        });
        entry.kills = entry.kills.saturating_add(1);
        let next = if is_boss_or_special {
            BestiaryUnlockTier::Complete
        } else {
            BestiaryUnlockTier::for_standard_kills(entry.kills)
        };
        if next > entry.tier {
            entry.tier = next;
        }
        entry.tier
    }

    /// Register talking to a town NPC, which fully unlocks its Bestiary entry.
    pub fn register_npc_chat(&mut self, npc_id: NpcId) -> BestiaryUnlockTier {
        let entry = self.entries.entry(npc_id).or_insert(BestiaryEntry {
            kills: 0,
            tier: BestiaryUnlockTier::None,
        });
        entry.tier = BestiaryUnlockTier::Complete;
        entry.tier
    }

    /// Recorded kills for an NPC, or 0 when unseen.
    pub fn kills(&self, npc_id: NpcId) -> u32 {
        self.entries.get(&npc_id).map_or(0, |entry| entry.kills)
    }

    /// Current tier for an NPC.
    pub fn tier(&self, npc_id: NpcId) -> BestiaryUnlockTier {
        self.entries
            .get(&npc_id)
            .map_or(BestiaryUnlockTier::None, |entry| entry.tier)
    }

    /// Full entry record, if the NPC has been encountered.
    pub fn entry(&self, npc_id: NpcId) -> Option<BestiaryEntry> {
        self.entries.get(&npc_id).copied()
    }

    /// Number of entries with at least the portrait unlock.
    pub fn discovered_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.tier.is_discovered())
            .count()
    }

    /// Completion percentage in `0.0..=100.0` over `total_entries`.
    pub fn completion_percent(&self, total_entries: u32) -> f32 {
        if total_entries == 0 {
            return 0.0;
        }
        let discovered = self.discovered_count() as u64;
        let total = u64::from(total_entries);
        let percent = (discovered.min(total) as f32 / total as f32) * 100.0;
        if percent > 100.0 { 100.0 } else { percent }
    }

    /// The Universal Pylon unlocks at 100% Bestiary completion.
    pub fn universal_pylon_unlocked(&self, total_entries: u32) -> bool {
        total_entries > 0 && self.discovered_count() as u64 >= u64::from(total_entries)
    }

    /// Current Zoologist shop milestone tier for this Bestiary.
    pub fn zoologist_tier(&self, total_entries: u32) -> ZoologistTier {
        if total_entries == 0 {
            return ZoologistTier::Locked;
        }
        let discovered = self.discovered_count() as u64;
        let total = u64::from(total_entries);
        let mut tier = ZoologistTier::Locked;
        for candidate in ZoologistTier::ALL {
            if discovered * 100 >= total * u64::from(candidate.percent()) {
                tier = candidate;
            }
        }
        tier
    }
}

/// Zoologist shop unlock milestones tied to Bestiary completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZoologistTier {
    Locked = 0,
    Percent10 = 1,
    Percent15 = 2,
    Percent25 = 3,
    Percent30 = 4,
    Percent35 = 5,
    Percent45 = 6,
    Percent50 = 7,
    Percent60 = 8,
    Percent70 = 9,
    Percent100 = 10,
}

impl ZoologistTier {
    /// All milestones in ascending order.
    pub const ALL: [Self; 10] = [
        Self::Percent10,
        Self::Percent15,
        Self::Percent25,
        Self::Percent30,
        Self::Percent35,
        Self::Percent45,
        Self::Percent50,
        Self::Percent60,
        Self::Percent70,
        Self::Percent100,
    ];

    /// Completion percentage required to reach this tier.
    pub const fn percent(self) -> u8 {
        match self {
            Self::Locked => 0,
            Self::Percent10 => 10,
            Self::Percent15 => 15,
            Self::Percent25 => 25,
            Self::Percent30 => 30,
            Self::Percent35 => 35,
            Self::Percent45 => 45,
            Self::Percent50 => 50,
            Self::Percent60 => 60,
            Self::Percent70 => 70,
            Self::Percent100 => 100,
        }
    }

    /// Whether any Zoologist milestone has been reached.
    pub const fn unlocked(self) -> bool {
        !matches!(self, Self::Locked)
    }
}

/// Notification produced whenever a 50-kill banner milestone is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BannerAward {
    /// Enemy type whose banner milestone was reached.
    pub npc_id: NpcId,
    /// Cumulative kills including this one (a multiple of 50).
    pub total_kills: u32,
    /// Number of banners awarded for this enemy so far.
    pub banner_count: u32,
}

/// Tracks enemy kills and banner milestones (one banner per 50 kills).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BannerTracker {
    kills: BTreeMap<NpcId, u32>,
    banners: BTreeMap<NpcId, u32>,
}

impl BannerTracker {
    /// Create an empty banner tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one kill of `npc_id`.
    ///
    /// Every 50th, 100th, 150th, ... kill awards one banner item and returns
    /// the award event.
    pub fn register_kill(&mut self, npc_id: NpcId) -> Option<BannerAward> {
        let kills = self.kills.entry(npc_id).or_insert(0);
        *kills = kills.saturating_add(1);
        if *kills % 50 != 0 {
            return None;
        }
        let total_kills = *kills;
        let banner_count = self.banners.entry(npc_id).or_insert(0);
        *banner_count = banner_count.saturating_add(1);
        Some(BannerAward {
            npc_id,
            total_kills,
            banner_count: *banner_count,
        })
    }

    /// Total kills recorded for an enemy type.
    pub fn total_kills(&self, npc_id: NpcId) -> u32 {
        self.kills.get(&npc_id).copied().unwrap_or(0)
    }

    /// Total banners awarded for an enemy type.
    pub fn banner_count(&self, npc_id: NpcId) -> u32 {
        self.banners.get(&npc_id).copied().unwrap_or(0)
    }
}

/// Combat multiplier granted by placing an enemy's banner nearby.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BannerBonus {
    /// Multiplier applied to damage dealt to the banner's enemy type.
    pub damage_dealt_multiplier: f32,
    /// Multiplier applied to damage taken from the banner's enemy type.
    pub damage_taken_multiplier: f32,
}

impl BannerBonus {
    /// No banner bonus (no matching banner nearby).
    pub const NONE: Self = Self {
        damage_dealt_multiplier: 1.0,
        damage_taken_multiplier: 1.0,
    };
    /// Classic Mode: +50% damage dealt, -25% damage taken.
    pub const CLASSIC: Self = Self {
        damage_dealt_multiplier: 1.5,
        damage_taken_multiplier: 0.75,
    };
    /// Expert/Master Mode: +100% damage dealt, -50% damage taken.
    pub const EXPERT: Self = Self {
        damage_dealt_multiplier: 2.0,
        damage_taken_multiplier: 0.5,
    };

    /// Scale outgoing damage to the target enemy type.
    pub fn scale_damage_dealt(&self, base_damage: f32) -> f32 {
        base_damage * self.damage_dealt_multiplier
    }

    /// Scale incoming damage from the target enemy type.
    pub fn scale_damage_taken(&self, base_damage: f32) -> f32 {
        base_damage * self.damage_taken_multiplier
    }
}

/// Compute the banner combat bonus against `target_npc`.
///
/// If any placed banner near the player matches `target_npc`, the bonus is
/// Classic (+50% dealt / -25% taken) or Expert/Master (+100% dealt / -50%
/// taken). Multiple copies of the same banner do not stack.
pub fn banner_combat_bonus(
    nearby_banners: &[NpcId],
    target_npc: NpcId,
    expert_or_master: bool,
) -> BannerBonus {
    if nearby_banners.contains(&target_npc) {
        if expert_or_master {
            BannerBonus::EXPERT
        } else {
            BannerBonus::CLASSIC
        }
    } else {
        BannerBonus::NONE
    }
}

/// Vanilla research category used to derive sacrifice requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResearchCategory {
    /// Weapons require 1 sacrifice.
    Weapon,
    /// Tools require 1 sacrifice.
    Tool,
    /// Armor pieces require 1 sacrifice.
    Armor,
    /// Accessories require 1 sacrifice.
    Accessory,
    /// Standard/healing potions require 20 sacrifices.
    Potion,
    /// Buff/rare potions require 30 sacrifices.
    BuffPotion,
    /// Bars require 25 sacrifices.
    Bar,
    /// Ores require 100 sacrifices.
    Ore,
    /// Placeable blocks require 100 sacrifices.
    Block,
    /// Walls require 100 sacrifices.
    Wall,
    /// Ammunition requires 99 sacrifices.
    Ammo,
    /// Coins require 100 sacrifices.
    Coin,
    /// Boss treasure bags require 3 sacrifices.
    BossBag,
    /// Fallback category for miscellaneous items.
    Other,
}

impl ResearchCategory {
    /// Sacrifice count required by vanilla Journey Mode research.
    pub const fn requirement(self) -> u16 {
        research_requirement(self)
    }
}

/// Return the vanilla sacrifice count for a research category.
pub const fn research_requirement(category: ResearchCategory) -> u16 {
    match category {
        ResearchCategory::Weapon
        | ResearchCategory::Tool
        | ResearchCategory::Armor
        | ResearchCategory::Accessory => 1,
        ResearchCategory::Potion => 20,
        ResearchCategory::BuffPotion => 30,
        ResearchCategory::Bar => 25,
        ResearchCategory::Ore => 100,
        ResearchCategory::Block | ResearchCategory::Wall => 100,
        ResearchCategory::Ammo => 99,
        ResearchCategory::Coin => 100,
        ResearchCategory::BossBag => 3,
        ResearchCategory::Other => 100,
    }
}

/// Result of sacrificing some items toward Journey Mode research.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResearchProgress {
    /// Item that was sacrificed.
    pub item_id: ItemId,
    /// Total sacrifices accumulated (capped at `required`).
    pub sacrificed: u16,
    /// Sacrifices needed to unlock duplication.
    pub required: u16,
    /// Sacrifices still needed, or 0 once unlocked.
    pub remaining: u16,
    /// True only on the call that crossed the unlock threshold.
    pub just_unlocked: bool,
    /// Whether the item is unlocked for duplication.
    pub unlocked: bool,
}

/// Stored research state for one item type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResearchEntry {
    /// Sacrifices accumulated so far.
    pub sacrificed: u16,
    /// Required sacrifice count.
    pub required: u16,
    /// Whether duplication is unlocked.
    pub unlocked: bool,
}

/// Journey Mode research tracker and duplication gate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResearchState {
    entries: BTreeMap<ItemId, ResearchEntry>,
}

impl ResearchState {
    /// Create empty research state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Entry for an item, if any has been sacrificed or recorded.
    pub fn entry(&self, item_id: ItemId) -> Option<ResearchEntry> {
        self.entries.get(&item_id).copied()
    }

    /// Sacrifices accumulated for an item.
    pub fn sacrificed(&self, item_id: ItemId) -> u16 {
        self.entries
            .get(&item_id)
            .map_or(0, |entry| entry.sacrificed)
    }

    /// Whether an item is unlocked for duplication.
    pub fn is_unlocked(&self, item_id: ItemId) -> bool {
        self.entries
            .get(&item_id)
            .is_some_and(|entry| entry.unlocked)
    }

    /// Number of item types unlocked for duplication.
    pub fn unlocked_count(&self) -> usize {
        self.entries.values().filter(|entry| entry.unlocked).count()
    }

    /// Sacrifice `count` items toward a requirement of `required`.
    ///
    /// `required` is clamped to at least 1. Once unlocked, further sacrifices
    /// are idempotent and never report `just_unlocked` again.
    pub fn sacrifice(&mut self, item_id: ItemId, count: u16, required: u16) -> ResearchProgress {
        let required = required.max(1);
        let entry = self.entries.entry(item_id).or_insert(ResearchEntry {
            sacrificed: 0,
            required,
            unlocked: false,
        });
        let was_unlocked = entry.unlocked;
        if !entry.unlocked {
            entry.required = required;
            entry.sacrificed = entry.sacrificed.saturating_add(count).min(required);
            if entry.sacrificed >= required {
                entry.unlocked = true;
            }
        }
        let just_unlocked = !was_unlocked && entry.unlocked;
        let remaining = if entry.unlocked {
            0
        } else {
            entry.required.saturating_sub(entry.sacrificed)
        };
        ResearchProgress {
            item_id,
            sacrificed: entry.sacrificed,
            required: entry.required,
            remaining,
            just_unlocked,
            unlocked: entry.unlocked,
        }
    }

    /// Whether an item can be duplicated (i.e. research is complete).
    pub fn can_duplicate(&self, item_id: ItemId) -> bool {
        self.is_unlocked(item_id)
    }

    /// Produce a duplicate stack of `max_stack` if the item is unlocked.
    ///
    /// Returns `None` when the item has not been fully researched. A zero
    /// `max_stack` is clamped to 1 so a duplication always yields an item.
    pub fn duplicate(&self, item_id: ItemId, max_stack: u16) -> Option<u16> {
        if self.is_unlocked(item_id) {
            Some(max_stack.max(1))
        } else {
            None
        }
    }
}

/// Journey Mode power toggles and sliders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JourneyPowers {
    /// Invincibility toggle.
    pub godmode: bool,
    /// Freeze world time toggle.
    pub time_frozen: bool,
    /// Time speed multiplier in `1.0..=24.0`.
    pub time_speed_mult: f32,
    /// Enemy spawn rate multiplier in `0.0..=10.0`.
    pub spawn_rate_mult: f32,
    /// Disable biome infection spread.
    pub infection_spread_disabled: bool,
    /// Extend block placement range.
    pub increased_placement_range: bool,
    /// Difficulty slider in `0.5..=3.0`.
    pub difficulty_slider: f32,
}

impl Default for JourneyPowers {
    fn default() -> Self {
        Self {
            godmode: false,
            time_frozen: false,
            time_speed_mult: 1.0,
            spawn_rate_mult: 1.0,
            infection_spread_disabled: false,
            increased_placement_range: false,
            difficulty_slider: 1.0,
        }
    }
}

impl JourneyPowers {
    /// Default Journey Mode powers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set time speed multiplier, clamped to `1.0..=24.0`.
    pub fn set_time_speed_mult(&mut self, value: f32) {
        self.time_speed_mult = clamp_finite(value, 1.0, 24.0, 1.0);
    }

    /// Set enemy spawn rate multiplier, clamped to `0.0..=10.0`.
    pub fn set_spawn_rate_mult(&mut self, value: f32) {
        self.spawn_rate_mult = clamp_finite(value, 0.0, 10.0, 1.0);
    }

    /// Set difficulty slider, clamped to `0.5..=3.0`.
    pub fn set_difficulty_slider(&mut self, value: f32) {
        self.difficulty_slider = clamp_finite(value, 0.5, 3.0, 1.0);
    }

    /// Clamp all float sliders back into their legal ranges.
    pub fn clamp(&mut self) {
        self.time_speed_mult = clamp_finite(self.time_speed_mult, 1.0, 24.0, 1.0);
        self.spawn_rate_mult = clamp_finite(self.spawn_rate_mult, 0.0, 10.0, 1.0);
        self.difficulty_slider = clamp_finite(self.difficulty_slider, 0.5, 3.0, 1.0);
    }
}

fn clamp_finite(value: f32, min: f32, max: f32, nan_fallback: f32) -> f32 {
    if value.is_nan() {
        nan_fallback
    } else if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npc(id: u16) -> NpcId {
        NpcId::new(id).unwrap()
    }

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    #[test]
    fn bestiary_standard_tiers_unlock_at_1_10_25_50() {
        let mut state = BestiaryState::new();
        let slime = npc(1);

        assert_eq!(state.tier(slime), BestiaryUnlockTier::None);
        assert_eq!(
            state.register_kill(slime, false),
            BestiaryUnlockTier::Portrait
        );
        assert_eq!(state.kills(slime), 1);

        for _ in 0..8 {
            assert_eq!(
                state.register_kill(slime, false),
                BestiaryUnlockTier::Portrait
            );
        }
        // Kill 10 -> Stats.
        assert_eq!(state.register_kill(slime, false), BestiaryUnlockTier::Stats);
        assert_eq!(state.kills(slime), 10);

        for _ in 0..14 {
            assert_eq!(state.register_kill(slime, false), BestiaryUnlockTier::Stats);
        }
        // Kill 25 -> Drops.
        assert_eq!(state.register_kill(slime, false), BestiaryUnlockTier::Drops);
        assert_eq!(state.kills(slime), 25);

        for _ in 0..24 {
            assert_eq!(state.register_kill(slime, false), BestiaryUnlockTier::Drops);
        }
        // Kill 50 -> Exact drop rates.
        assert_eq!(
            state.register_kill(slime, false),
            BestiaryUnlockTier::ExactDropRates
        );
        assert_eq!(state.kills(slime), 50);
        assert_eq!(
            state.register_kill(slime, false),
            BestiaryUnlockTier::ExactDropRates
        );
        assert_eq!(state.kills(slime), 51);
        assert_eq!(
            state.entry(slime),
            Some(BestiaryEntry {
                kills: 51,
                tier: BestiaryUnlockTier::ExactDropRates,
            })
        );
    }

    #[test]
    fn bestiary_boss_and_town_npc_unlock_fully_immediately() {
        let mut state = BestiaryState::new();
        let boss = npc(50);
        let guide = npc(22);

        assert_eq!(
            state.register_kill(boss, true),
            BestiaryUnlockTier::Complete
        );
        assert_eq!(state.kills(boss), 1);
        assert_eq!(state.tier(boss), BestiaryUnlockTier::Complete);

        assert_eq!(state.register_npc_chat(guide), BestiaryUnlockTier::Complete);
        assert_eq!(state.tier(guide), BestiaryUnlockTier::Complete);
        assert_eq!(state.discovered_count(), 2);
        assert!(state.tier(boss).is_complete());
        assert!(state.tier(guide).is_complete());
    }

    #[test]
    fn bestiary_completion_percent_and_universal_pylon() {
        let mut state = BestiaryState::new();
        assert_eq!(state.completion_percent(0), 0.0);
        assert!(!state.universal_pylon_unlocked(0));

        let total = 4;
        assert_eq!(state.completion_percent(total), 0.0);
        assert!(!state.universal_pylon_unlocked(total));

        state.register_kill(npc(1), false);
        state.register_kill(npc(2), true);
        assert!((state.completion_percent(total) - 50.0).abs() < f32::EPSILON);
        assert!(!state.universal_pylon_unlocked(total));

        state.register_npc_chat(npc(3));
        assert!((state.completion_percent(total) - 75.0).abs() < f32::EPSILON);
        assert!(!state.universal_pylon_unlocked(total));

        // Extra kills on an already-discovered NPC do not increase completion.
        state.register_kill(npc(1), false);
        assert!((state.completion_percent(total) - 75.0).abs() < f32::EPSILON);

        state.register_kill(npc(4), false);
        assert!((state.completion_percent(total) - 100.0).abs() < f32::EPSILON);
        assert!(state.universal_pylon_unlocked(total));
    }

    #[test]
    fn bestiary_zoologist_shop_milestones() {
        let mut state = BestiaryState::new();
        let total = 100;
        assert_eq!(state.zoologist_tier(total), ZoologistTier::Locked);

        let milestones = [
            (10, ZoologistTier::Percent10),
            (15, ZoologistTier::Percent15),
            (25, ZoologistTier::Percent25),
            (30, ZoologistTier::Percent30),
            (35, ZoologistTier::Percent35),
            (45, ZoologistTier::Percent45),
            (50, ZoologistTier::Percent50),
            (60, ZoologistTier::Percent60),
            (70, ZoologistTier::Percent70),
            (100, ZoologistTier::Percent100),
        ];

        let mut next_id = 1u16;
        let mut discovered = 0u16;
        for (threshold, expected) in milestones {
            if threshold == 10 {
                while discovered < 9 {
                    state.register_kill(npc(next_id), false);
                    next_id += 1;
                    discovered += 1;
                }
                assert_eq!(state.zoologist_tier(total), ZoologistTier::Locked);
            }
            while discovered < threshold {
                state.register_kill(npc(next_id), false);
                next_id += 1;
                discovered += 1;
            }
            assert_eq!(state.zoologist_tier(total), expected);
            assert_eq!(expected.percent(), threshold as u8);
            assert!(expected.unlocked());
        }
        assert!(!ZoologistTier::Locked.unlocked());
        assert_eq!(state.discovered_count(), 100);
    }

    #[test]
    fn banner_awards_every_50_kills_per_enemy_type() {
        let mut tracker = BannerTracker::new();
        let slime = npc(1);
        let zombie = npc(2);

        for _ in 0..49 {
            assert_eq!(tracker.register_kill(slime), None);
        }
        assert_eq!(tracker.banner_count(slime), 0);
        assert_eq!(
            tracker.register_kill(slime),
            Some(BannerAward {
                npc_id: slime,
                total_kills: 50,
                banner_count: 1,
            })
        );
        assert_eq!(tracker.total_kills(slime), 50);
        assert_eq!(tracker.banner_count(slime), 1);

        for _ in 0..49 {
            assert_eq!(tracker.register_kill(slime), None);
        }
        assert_eq!(
            tracker.register_kill(slime),
            Some(BannerAward {
                npc_id: slime,
                total_kills: 100,
                banner_count: 2,
            })
        );
        for _ in 0..49 {
            assert_eq!(tracker.register_kill(slime), None);
        }
        assert_eq!(
            tracker.register_kill(slime),
            Some(BannerAward {
                npc_id: slime,
                total_kills: 150,
                banner_count: 3,
            })
        );
        assert_eq!(tracker.banner_count(slime), 3);

        // Separate NPC kill counts and banners are independent.
        assert_eq!(tracker.total_kills(zombie), 0);
        assert_eq!(tracker.register_kill(zombie), None);
        assert_eq!(tracker.total_kills(zombie), 1);
        assert_eq!(tracker.banner_count(zombie), 0);
    }

    #[test]
    fn banner_combat_bonus_classic_vs_expert_and_matching() {
        let slime = npc(1);
        let zombie = npc(2);

        let none = banner_combat_bonus(&[], slime, false);
        assert_eq!(none, BannerBonus::NONE);
        assert_eq!(none.damage_dealt_multiplier, 1.0);
        assert_eq!(none.damage_taken_multiplier, 1.0);

        // Banner for another enemy does not help.
        let wrong = banner_combat_bonus(&[zombie], slime, false);
        assert_eq!(wrong, BannerBonus::NONE);

        let classic = banner_combat_bonus(&[slime], slime, false);
        assert_eq!(classic, BannerBonus::CLASSIC);
        assert_eq!(classic.damage_dealt_multiplier, 1.5);
        assert_eq!(classic.damage_taken_multiplier, 0.75);
        assert_eq!(classic.scale_damage_dealt(100.0), 150.0);
        assert_eq!(classic.scale_damage_taken(100.0), 75.0);

        let expert = banner_combat_bonus(&[zombie, slime], slime, true);
        assert_eq!(expert, BannerBonus::EXPERT);
        assert_eq!(expert.damage_dealt_multiplier, 2.0);
        assert_eq!(expert.damage_taken_multiplier, 0.5);
        assert_eq!(expert.scale_damage_dealt(40.0), 80.0);
        assert_eq!(expert.scale_damage_taken(40.0), 20.0);

        // Duplicate banners never stack.
        let duplicate = banner_combat_bonus(&[slime, slime, slime], slime, true);
        assert_eq!(duplicate, BannerBonus::EXPERT);
    }

    #[test]
    fn research_requirements_match_vanilla_categories() {
        assert_eq!(research_requirement(ResearchCategory::Weapon), 1);
        assert_eq!(research_requirement(ResearchCategory::Tool), 1);
        assert_eq!(research_requirement(ResearchCategory::Armor), 1);
        assert_eq!(research_requirement(ResearchCategory::Accessory), 1);
        assert_eq!(research_requirement(ResearchCategory::Potion), 20);
        assert_eq!(research_requirement(ResearchCategory::BuffPotion), 30);
        assert_eq!(research_requirement(ResearchCategory::Bar), 25);
        assert_eq!(research_requirement(ResearchCategory::Ore), 100);
        assert_eq!(research_requirement(ResearchCategory::Block), 100);
        assert_eq!(research_requirement(ResearchCategory::Wall), 100);
        assert_eq!(research_requirement(ResearchCategory::Ammo), 99);
        assert_eq!(research_requirement(ResearchCategory::Coin), 100);
        assert_eq!(research_requirement(ResearchCategory::BossBag), 3);
        assert_eq!(ResearchCategory::Ammo.requirement(), 99);
    }

    #[test]
    fn research_progress_unlock_and_duplication() {
        let mut research = ResearchState::new();
        let iron_ore = item(10);
        let sword = item(11);

        assert!(!research.can_duplicate(iron_ore));
        assert_eq!(research.duplicate(iron_ore, 9999), None);
        assert_eq!(research.sacrificed(iron_ore), 0);

        let p1 = research.sacrifice(iron_ore, 40, 100);
        assert_eq!(p1.remaining, 60);
        assert!(!p1.just_unlocked);
        assert!(!p1.unlocked);
        assert_eq!(p1.sacrificed, 40);
        assert_eq!(p1.required, 100);
        assert!(!research.can_duplicate(iron_ore));

        let p2 = research.sacrifice(iron_ore, 50, 100);
        assert_eq!(p2.remaining, 10);
        assert!(!p2.just_unlocked);
        assert!(!p2.unlocked);
        assert_eq!(p2.sacrificed, 90);
        assert!(!research.can_duplicate(iron_ore));

        let p3 = research.sacrifice(iron_ore, 10, 100);
        assert_eq!(p3.remaining, 0);
        assert!(p3.just_unlocked);
        assert!(p3.unlocked);
        assert_eq!(p3.sacrificed, 100);
        assert!(research.can_duplicate(iron_ore));
        assert_eq!(research.duplicate(iron_ore, 9999), Some(9999));
        assert_eq!(research.duplicate(iron_ore, 0), Some(1));

        // Subsequent sacrifices stay unlocked and do not re-trigger just_unlocked.
        let p4 = research.sacrifice(iron_ore, 10, 100);
        assert_eq!(p4.remaining, 0);
        assert!(!p4.just_unlocked);
        assert!(p4.unlocked);
        assert_eq!(p4.sacrificed, 100);

        // Single-sacrifice weapon class.
        let s1 = research.sacrifice(sword, 1, research_requirement(ResearchCategory::Weapon));
        assert!(s1.just_unlocked);
        assert!(s1.unlocked);
        assert_eq!(s1.remaining, 0);
        assert_eq!(research.duplicate(sword, 1), Some(1));

        // Unrelated item is still locked.
        let bar = item(12);
        assert!(!research.can_duplicate(bar));
        assert_eq!(research.duplicate(bar, 99), None);
        assert_eq!(research.unlocked_count(), 2);

        // Required count of zero is clamped to one and count zero does nothing.
        let torch = item(13);
        let t0 = research.sacrifice(torch, 0, 0);
        assert_eq!(t0.required, 1);
        assert_eq!(t0.remaining, 1);
        assert!(!t0.unlocked);
        assert!(!t0.just_unlocked);
        let t1 = research.sacrifice(torch, 1, 0);
        assert!(t1.just_unlocked);
        assert_eq!(t1.required, 1);
        assert_eq!(t1.remaining, 0);
    }

    #[test]
    fn journey_powers_defaults_toggles_and_clamping() {
        let mut powers = JourneyPowers::default();
        assert!(!powers.godmode);
        assert!(!powers.time_frozen);
        assert_eq!(powers.time_speed_mult, 1.0);
        assert_eq!(powers.spawn_rate_mult, 1.0);
        assert!(!powers.infection_spread_disabled);
        assert!(!powers.increased_placement_range);
        assert_eq!(powers.difficulty_slider, 1.0);

        powers.godmode = true;
        powers.time_frozen = true;
        powers.infection_spread_disabled = true;
        powers.increased_placement_range = true;
        assert!(powers.godmode);
        assert!(powers.time_frozen);
        assert!(powers.infection_spread_disabled);
        assert!(powers.increased_placement_range);

        powers.set_time_speed_mult(0.0);
        assert_eq!(powers.time_speed_mult, 1.0);
        powers.set_time_speed_mult(25.0);
        assert_eq!(powers.time_speed_mult, 24.0);
        powers.set_time_speed_mult(12.0);
        assert_eq!(powers.time_speed_mult, 12.0);
        powers.set_time_speed_mult(f32::NAN);
        assert_eq!(powers.time_speed_mult, 1.0);
        powers.set_time_speed_mult(f32::INFINITY);
        assert_eq!(powers.time_speed_mult, 24.0);

        powers.set_spawn_rate_mult(-3.0);
        assert_eq!(powers.spawn_rate_mult, 0.0);
        powers.set_spawn_rate_mult(99.0);
        assert_eq!(powers.spawn_rate_mult, 10.0);
        powers.set_spawn_rate_mult(2.5);
        assert_eq!(powers.spawn_rate_mult, 2.5);
        powers.set_spawn_rate_mult(f32::NAN);
        assert_eq!(powers.spawn_rate_mult, 1.0);

        powers.set_difficulty_slider(0.1);
        assert_eq!(powers.difficulty_slider, 0.5);
        powers.set_difficulty_slider(5.0);
        assert_eq!(powers.difficulty_slider, 3.0);
        powers.set_difficulty_slider(1.5);
        assert_eq!(powers.difficulty_slider, 1.5);
        powers.set_difficulty_slider(f32::NAN);
        assert_eq!(powers.difficulty_slider, 1.0);

        // Direct field mutation can be re-clamped.
        powers.time_speed_mult = 100.0;
        powers.spawn_rate_mult = -1.0;
        powers.difficulty_slider = 0.0;
        powers.clamp();
        assert_eq!(powers.time_speed_mult, 24.0);
        assert_eq!(powers.spawn_rate_mult, 0.0);
        assert_eq!(powers.difficulty_slider, 0.5);
    }
}
