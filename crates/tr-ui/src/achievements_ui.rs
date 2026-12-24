#![forbid(unsafe_code)]

//! Vanilla Terraria 1.4.6.2 achievements catalog and UI screen state.
//!
//! The catalog mirrors the 114 vanilla achievements across the four in-game
//! categories. The screen state is deliberately independent of any renderer or
//! platform layer so it can be driven by unit tests and the app shell alike.

use std::collections::HashMap;

use AchievementCategory::{Challenger, Collector, Explorer, Slayer};

/// Categories used by the Terraria achievements browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AchievementCategory {
    Slayer,
    Collector,
    Explorer,
    Challenger,
}

impl AchievementCategory {
    /// All categories in their vanilla display order.
    pub const ALL: [AchievementCategory; 4] = [Slayer, Collector, Explorer, Challenger];

    /// Human-readable category label.
    pub fn label(self) -> &'static str {
        match self {
            AchievementCategory::Slayer => "Slayer",
            AchievementCategory::Collector => "Collector",
            AchievementCategory::Explorer => "Explorer",
            AchievementCategory::Challenger => "Challenger",
        }
    }
}

/// Static definition of a single achievement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AchievementDef {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub category: AchievementCategory,
    pub icon_index: u16,
    pub target_progress: u32,
}

/// Mutable progress tracked for an achievement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AchievementProgress {
    pub current: u32,
    pub unlocked: bool,
}

const fn def(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    category: AchievementCategory,
    icon_index: u16,
    target_progress: u32,
) -> AchievementDef {
    AchievementDef {
        id,
        title,
        description,
        category,
        icon_index,
        target_progress,
    }
}

/// Complete vanilla Terraria 1.4.6.2 achievement catalog (114 entries).
pub static ACHIEVEMENTS: &[AchievementDef] = &[
    def(
        "TIMBER",
        "Timber!!",
        "Chop down your first tree.",
        Explorer,
        0,
        1,
    ),
    def(
        "BENCHED",
        "Benched",
        "Craft your first work bench.",
        Collector,
        1,
        1,
    ),
    def(
        "NO_HOBO",
        "No Hobo",
        "Build a house suitable for your first town NPC.",
        Explorer,
        2,
        1,
    ),
    def(
        "OBTAIN_HAMMER",
        "Obtain Ham...",
        "Obtain a hammer.",
        Collector,
        3,
        1,
    ),
    def(
        "OOO_SHINY",
        "Ooo, Shiny!",
        "Mine your first piece of gold.",
        Collector,
        4,
        1,
    ),
    def(
        "HEART_BREAKER",
        "Heart Breaker",
        "Discover and smash your first heart crystal underground.",
        Explorer,
        5,
        1,
    ),
    def(
        "HEAVY_METAL",
        "Heavy Metal",
        "Obtain an anvil or lead anvil.",
        Collector,
        6,
        1,
    ),
    def(
        "I_AM_LOOT",
        "I Am Loot!",
        "Discover a golden chest underground and take a peek.",
        Explorer,
        7,
        1,
    ),
    def(
        "STAR_POWER",
        "Star Power",
        "Get a mana crystal.",
        Collector,
        8,
        1,
    ),
    def(
        "HOLD_ON_TIGHT",
        "Hold On Tight!",
        "Equip your first grappling hook.",
        Collector,
        9,
        1,
    ),
    def(
        "EYE_ON_YOU",
        "Eye on You",
        "Defeat the Eye of Cthulhu.",
        Slayer,
        10,
        1,
    ),
    def(
        "SMASHING_POPPET",
        "Smashing, Poppet!",
        "Defeat the Wall of Flesh.",
        Slayer,
        11,
        1,
    ),
    def(
        "WORM_FODDER",
        "Worm Fodder",
        "Defeat the Eater of Worlds.",
        Slayer,
        12,
        1,
    ),
    def(
        "MASTERMIND",
        "Mastermind",
        "Defeat the Brain of Cthulhu.",
        Slayer,
        13,
        1,
    ),
    def(
        "WHERES_MY_HONEY",
        "Where's My Honey?",
        "Defeat the Queen Bee.",
        Slayer,
        14,
        1,
    ),
    def(
        "STING_OPERATION",
        "Sting Operation",
        "Defeat a Hornet.",
        Slayer,
        15,
        1,
    ),
    def("BONED", "Boned", "Defeat Skeletron.", Slayer, 16, 1),
    def(
        "DUNGEON_HEIST",
        "Dungeon Heist",
        "Discover the Dungeon beneath the surface.",
        Explorer,
        17,
        1,
    ),
    def(
        "ITS_GETTING_HOT_IN_HERE",
        "It's Getting Hot in Here",
        "Defeat the Wall of Flesh.",
        Slayer,
        18,
        1,
    ),
    def(
        "MINER_FOR_FIRE",
        "Miner for Fire",
        "Defeat The Destroyer.",
        Slayer,
        19,
        1,
    ),
    def(
        "STILL_HUNGRY",
        "Still Hungry",
        "Defeat the Wall of Flesh in Expert Mode.",
        Slayer,
        20,
        1,
    ),
    def(
        "ITS_HARD",
        "It's Hard",
        "Unlock Hardmode for the first time.",
        Slayer,
        21,
        1,
    ),
    def(
        "BEGONE_EVIL",
        "Begone, Evil!",
        "Defeat the Wall of Flesh and enter Hardmode.",
        Slayer,
        22,
        1,
    ),
    def(
        "EXTRA_SHINY",
        "Extra Shiny!",
        "Defeat The Twins.",
        Slayer,
        23,
        1,
    ),
    def(
        "HEAD_IN_THE_CLOUDS",
        "Head in the Clouds",
        "Defeat Skeletron Prime.",
        Slayer,
        24,
        1,
    ),
    def(
        "LIKE_A_BOSS",
        "Like a Boss",
        "Defeat a mechanical boss.",
        Slayer,
        25,
        1,
    ),
    def(
        "BUCKETS_OF_BOLTS",
        "Buckets of Bolts",
        "Defeat The Destroyer.",
        Slayer,
        26,
        1,
    ),
    def(
        "DRAX_ATTAX",
        "Drax Attax",
        "Defeat The Destroyer and obtain Hallowed Bars.",
        Slayer,
        27,
        1,
    ),
    def(
        "PHOTOSYNTHESIS",
        "Photosynthesis",
        "Defeat Plantera.",
        Slayer,
        28,
        1,
    ),
    def(
        "GET_A_LIFE",
        "Get a Life",
        "Defeat The Twins.",
        Slayer,
        29,
        1,
    ),
    def(
        "THE_GREAT_SOUTHERN_PLANTKILL",
        "The Great Southern Plantkill",
        "Defeat Plantera in the Underground Jungle.",
        Slayer,
        30,
        1,
    ),
    def(
        "TEMPLE_RAIDER",
        "Temple Raider",
        "Discover the Jungle Temple.",
        Explorer,
        31,
        1,
    ),
    def(
        "LIHZAHRDIAN_IDOL",
        "Lihzahrdian Idol",
        "Defeat Golem.",
        Slayer,
        32,
        1,
    ),
    def(
        "ROBBING_THE_GRAVE",
        "Robbing the Grave",
        "Defeat Skeletron and enter the Dungeon.",
        Slayer,
        33,
        1,
    ),
    def(
        "BIG_BOOTY",
        "Big Booty",
        "Defeat Golem and claim the treasure.",
        Slayer,
        34,
        1,
    ),
    def(
        "FISH_OUT_OF_WATER",
        "Fish Out of Water",
        "Defeat Duke Fishron.",
        Slayer,
        35,
        1,
    ),
    def(
        "OBSESSIVE_DEVOTION",
        "Obsessive Devotion",
        "Defeat the Lunatic Cultist.",
        Slayer,
        36,
        1,
    ),
    def(
        "STAR_DESTROYER",
        "Star Destroyer",
        "Defeat the Lunatic Cultist and awaken the Moon Lord.",
        Slayer,
        37,
        1,
    ),
    def(
        "CHAMPION_OF_TERRARIA",
        "Champion of Terraria",
        "Defeat the Moon Lord.",
        Slayer,
        38,
        1,
    ),
    def(
        "BLOODBATH",
        "Bloodbath",
        "Defeat 100 enemies during a Blood Moon.",
        Slayer,
        39,
        1,
    ),
    def(
        "SLIPPERY_SHINOBI",
        "Slippery Shinobi",
        "Defeat King Slime.",
        Slayer,
        40,
        1,
    ),
    def(
        "GOBLIN_PUNTER",
        "Goblin Punter",
        "Defeat a Goblin Army invasion.",
        Slayer,
        41,
        1,
    ),
    def(
        "WALK_THE_PLANK",
        "Walk the Plank",
        "Defeat a Pirate Invasion.",
        Slayer,
        42,
        1,
    ),
    def(
        "DO_YOU_WANT_TO_SLAY_A_SNOWMAN",
        "Do You Want to Slay a Snowman?",
        "Defeat the Frost Legion.",
        Slayer,
        43,
        1,
    ),
    def(
        "TIN_FOIL_HATTER",
        "Tin-Foil Hatter",
        "Defeat the Martian Madness event.",
        Slayer,
        44,
        1,
    ),
    def(
        "BALEFUL_HARVEST",
        "Baleful Harvest",
        "Defeat the Pumpkin Moon event.",
        Slayer,
        45,
        1,
    ),
    def(
        "ICE_SCREAM",
        "Ice Scream",
        "Defeat the Frost Moon event.",
        Slayer,
        46,
        1,
    ),
    def(
        "STICKY_SITUATION",
        "Sticky Situation",
        "Defeat Queen Slime in the Hallow.",
        Slayer,
        47,
        1,
    ),
    def(
        "REAL_ESTATE_AGENT",
        "Real Estate Agent",
        "Have all town NPCs move into a house.",
        Explorer,
        48,
        1,
    ),
    def(
        "NOT_THE_BEES",
        "Not the Bees!",
        "Defeat Queen Bee and her hive.",
        Slayer,
        49,
        1,
    ),
    def(
        "JEEPERS_CREEPERS",
        "Jeepers Creepers",
        "Stumble into a spider cavern in the underground.",
        Explorer,
        50,
        1,
    ),
    def(
        "FUNKYTOWN",
        "Funkytown",
        "Visit the Glowing Mushroom biome.",
        Explorer,
        51,
        1,
    ),
    def("INTO_ORBIT", "Into Orbit", "Reach Space.", Explorer, 52, 1),
    def(
        "ROCK_BOTTOM",
        "Rock Bottom",
        "Reach the Underworld.",
        Explorer,
        53,
        1,
    ),
    def(
        "MECHA_MAYHEM",
        "Mecha Mayhem",
        "Defeat all three mechanical bosses.",
        Slayer,
        54,
        1,
    ),
    def(
        "GELATIN_WORLD_TOUR",
        "Gelatin World Tour",
        "Defeat every type of slime.",
        Slayer,
        55,
        24,
    ),
    def(
        "FASHION_STATEMENT",
        "Fashion Statement",
        "Equip a full set of armor.",
        Collector,
        56,
        1,
    ),
    def(
        "VEHICULAR_MANSLAUGHTER",
        "Vehicular Manslaughter",
        "Defeat 50 enemies with a minecart.",
        Slayer,
        57,
        1,
    ),
    def(
        "BULLDOZER",
        "Bulldozer",
        "Defeat 50 enemies with a drill.",
        Slayer,
        58,
        1,
    ),
    def(
        "THERE_ARE_SOME_WHO_CALL_HIM",
        "There are Some Who Call Him...",
        "Defeat Tim, the wizard.",
        Slayer,
        59,
        1,
    ),
    def(
        "DECEIVER_OF_FOOLS",
        "Deceiver of Fools",
        "Defeat a Mimic.",
        Slayer,
        60,
        1,
    ),
    def(
        "SWORD_OF_THE_HERO",
        "Sword of the Hero",
        "Obtain the Terra Blade.",
        Collector,
        61,
        1,
    ),
    def(
        "LUCKY_BREAK",
        "Lucky Break",
        "Survive a lethal fall with 1 health.",
        Challenger,
        62,
        1,
    ),
    def(
        "THROWING_LINES",
        "Throwing Lines",
        "Obtain a yo-yo.",
        Collector,
        63,
        1,
    ),
    def(
        "DYE_HARD",
        "Dye Hard",
        "Equip dye in every dye slot.",
        Collector,
        64,
        1,
    ),
    def(
        "SICK_THROW",
        "Sick Throw",
        "Defeat an enemy with a yo-yo.",
        Challenger,
        65,
        1,
    ),
    def(
        "THE_FREQUENT_FLYER",
        "The Frequent Flyer",
        "Fly a kite on a windy day.",
        Explorer,
        66,
        1,
    ),
    def(
        "THE_CAVALRY",
        "The Cavalry",
        "Equip a mount.",
        Collector,
        67,
        1,
    ),
    def(
        "COMPLETELY_AWESOME",
        "Completely Awesome",
        "Obtain the Minishark.",
        Collector,
        68,
        1,
    ),
    def(
        "TIL_DEATH",
        "Til Death",
        "Defeat 100 enemies with a yo-yo.",
        Slayer,
        69,
        1,
    ),
    def(
        "ARCHAEOLOGIST",
        "Archaeologist",
        "Use the Extractinator.",
        Explorer,
        70,
        1,
    ),
    def(
        "PRETTY_IN_PINK",
        "Pretty in Pink",
        "Equip pink dye.",
        Collector,
        71,
        1,
    ),
    def(
        "RAINBOWS_AND_UNICORNS",
        "Rainbows and Unicorns",
        "Equip the Unicorn Mount.",
        Collector,
        72,
        1,
    ),
    def(
        "YOU_AND_WHAT_ARMY",
        "You and What Army?",
        "Summon nine minions at once.",
        Challenger,
        73,
        1,
    ),
    def(
        "PRISMANCER",
        "Prismancer",
        "Obtain a Prism.",
        Collector,
        74,
        1,
    ),
    def(
        "IT_CAN_TALK",
        "It Can Talk?!",
        "Talk to the Truffle NPC.",
        Explorer,
        75,
        1,
    ),
    def(
        "WATCH_YOUR_STEP",
        "Watch Your Step",
        "Die to a trap.",
        Challenger,
        76,
        1,
    ),
    def(
        "MARATHON_MEDALIST",
        "Marathon Medalist",
        "Travel 26.2 miles on foot.",
        Explorer,
        77,
        1,
    ),
    def(
        "GLORIOUS_GOLDEN_POLE",
        "Glorious Golden Pole",
        "Obtain the Golden Fishing Rod.",
        Collector,
        78,
        1,
    ),
    def(
        "SERVANT_IN_TRAINING",
        "Servant-in-Training",
        "Complete your first fishing quest for the Angler.",
        Challenger,
        79,
        1,
    ),
    def(
        "GOOD_LITTLE_SLAVE",
        "Good Little Slave",
        "Complete 10 fishing quests for the Angler.",
        Challenger,
        80,
        10,
    ),
    def(
        "TROUT_MONKEY",
        "Trout Monkey",
        "Complete 25 fishing quests for the Angler.",
        Challenger,
        81,
        25,
    ),
    def(
        "FAST_AND_FISHIOUS",
        "Fast and Fishious",
        "Complete 50 fishing quests for the Angler.",
        Challenger,
        82,
        50,
    ),
    def(
        "SUPREME_HELPER_MINION",
        "Supreme Helper Minion!",
        "Complete 200 fishing quests for the Angler.",
        Challenger,
        83,
        200,
    ),
    def(
        "TOPPED_OFF",
        "Topped Off",
        "Reach maximum life and mana.",
        Collector,
        84,
        1,
    ),
    def(
        "SLAYER_OF_WORLDS",
        "Slayer of Worlds",
        "Defeat every boss in Terraria.",
        Slayer,
        85,
        1,
    ),
    def(
        "YOU_CAN_DO_IT",
        "You Can Do It!",
        "Complete the tutorial.",
        Explorer,
        86,
        1,
    ),
    def(
        "MATCHING_ATTIRE",
        "Matching Attire",
        "Equip a matching armor set.",
        Collector,
        87,
        1,
    ),
    def(
        "DEFEAT_EMPRESS_OF_LIGHT",
        "Defeat Empress of Light",
        "Defeat the Empress of Light.",
        Slayer,
        88,
        1,
    ),
    def(
        "DEFEAT_QUEEN_SLIME",
        "Defeat Queen Slime",
        "Defeat Queen Slime.",
        Slayer,
        89,
        1,
    ),
    def(
        "DEFEAT_DREADNAUTILUS",
        "Defeat Dreadnautilus",
        "Defeat the Dreadnautilus.",
        Slayer,
        90,
        1,
    ),
    def(
        "DEFEAT_OLD_ONES_ARMY_TIER3",
        "Defeat Old One's Army Tier 3",
        "Defeat the Old One's Army Tier 3.",
        Slayer,
        91,
        1,
    ),
    def(
        "GET_TERRASPARK_BOOTS",
        "Get Terraspark Boots",
        "Craft the Terraspark Boots.",
        Collector,
        92,
        1,
    ),
    def(
        "THROW_A_PARTY",
        "Throw a Party",
        "Throw a party with the Party Girl.",
        Challenger,
        93,
        1,
    ),
    def(
        "FOUND_GRAVEYARD",
        "Found Graveyard",
        "Discover a Graveyard biome.",
        Explorer,
        94,
        1,
    ),
    def(
        "GO_LAVA_FISHING",
        "Go Lava Fishing",
        "Fish in lava.",
        Explorer,
        95,
        1,
    ),
    def(
        "TURN_GNOME_TO_STATUE",
        "Turn Gnome to Statue",
        "Turn a Gnome into a statue.",
        Explorer,
        96,
        1,
    ),
    def(
        "TALK_TO_NPC_AT_MAX_HAPPINESS",
        "Talk to NPC at Max Happiness",
        "Talk to an NPC at maximum happiness.",
        Explorer,
        97,
        1,
    ),
    def(
        "PET_THE_PET",
        "Pet the Pet",
        "Pet a pet.",
        Challenger,
        98,
        1,
    ),
    def(
        "FIND_A_FAIRY",
        "Find a Fairy",
        "Find a Fairy.",
        Explorer,
        99,
        1,
    ),
    def(
        "DIE_TO_DEAD_MANS_CHEST",
        "Die to Dead Man's Chest",
        "Die to a Dead Man's Chest.",
        Challenger,
        100,
        1,
    ),
    def(
        "DEFEAT_DEERCLOPS",
        "Defeat Deerclops",
        "Defeat the Deerclops.",
        Slayer,
        101,
        1,
    ),
    def(
        "GET_GOLDEN_DELIGHT",
        "Get Golden Delight",
        "Cook Golden Delight.",
        Collector,
        102,
        1,
    ),
    def(
        "DRINK_BOTTLED_WATER_WHILE_DROWNING",
        "Drink Bottled Water While Drowning",
        "Drink bottled water while drowning.",
        Challenger,
        103,
        1,
    ),
    def(
        "GET_CELL_PHONE",
        "Get Cell Phone",
        "Craft the Cell Phone.",
        Collector,
        104,
        1,
    ),
    def(
        "GET_ANKH_SHIELD",
        "Get Ankh Shield",
        "Craft the Ankh Shield.",
        Collector,
        105,
        1,
    ),
    def(
        "GET_ZENITH",
        "Get Zenith",
        "Craft the Zenith.",
        Collector,
        106,
        1,
    ),
    def(
        "JOUSTING_JOUST",
        "Jousting Joust",
        "Joust with a mount.",
        Challenger,
        107,
        1,
    ),
    def(
        "ALL_TOWN_SLIMES",
        "All Town Slimes",
        "Find all town slimes.",
        Explorer,
        108,
        8,
    ),
    def(
        "TRANSMUTE_ITEM",
        "Transmute Item",
        "Transmute an item at the Shimmer.",
        Collector,
        109,
        1,
    ),
    def(
        "PURIFY_ENTIRE_WORLD",
        "Purify Entire World",
        "Purify the entire world.",
        Explorer,
        110,
        1,
    ),
    def(
        "TO_INFINITY_AND_BEYOND",
        "To Infinity and Beyond",
        "Reach the edge of space and beyond.",
        Explorer,
        111,
        1,
    ),
    def(
        "BLACK_MIRROR",
        "Black Mirror",
        "Teleport home with a Magic Mirror during a Blood Moon.",
        Challenger,
        112,
        1,
    ),
    def(
        "RARE_ENCHANTMENT",
        "Rare Enchantment",
        "Obtain a rare enchantment.",
        Collector,
        113,
        1,
    ),
];

/// UI state for the achievements browser screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AchievementsUiState {
    pub open: bool,
    pub category_filter: Option<AchievementCategory>,
    pub show_completed_only: bool,
    pub hide_completed: bool,
    pub scroll_offset: usize,
    pub visible_count: usize,
    pub selected_id: Option<&'static str>,
    pub progress: HashMap<&'static str, AchievementProgress>,
}

impl Default for AchievementsUiState {
    fn default() -> Self {
        Self {
            open: false,
            category_filter: None,
            show_completed_only: false,
            hide_completed: false,
            scroll_offset: 0,
            visible_count: 6,
            selected_id: None,
            progress: HashMap::new(),
        }
    }
}

impl AchievementsUiState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the complete vanilla achievements catalog.
    pub fn catalog() -> &'static [AchievementDef] {
        ACHIEVEMENTS
    }

    /// Find a catalog definition by its stable ID.
    pub fn find(&self, id: &str) -> Option<&'static AchievementDef> {
        ACHIEVEMENTS.iter().find(|entry| entry.id == id)
    }

    /// Unlock an achievement. Returns `true` only on the first unlock so the UI
    /// can show a toast once.
    pub fn unlock(&mut self, id: &str) -> bool {
        let Some(def) = self.find(id) else {
            return false;
        };
        let entry = self.progress.entry(def.id).or_default();
        if entry.unlocked {
            return false;
        }
        entry.current = entry.current.max(def.target_progress);
        entry.unlocked = true;
        true
    }

    /// Add progress toward an achievement. Returns `true` if this increment
    /// newly unlocked it.
    pub fn add_progress(&mut self, id: &str, delta: u32) -> bool {
        let Some(def) = self.find(id) else {
            return false;
        };
        if delta == 0 {
            return false;
        }
        let target = def.target_progress.max(1);
        let entry = self.progress.entry(def.id).or_default();
        if entry.unlocked {
            return false;
        }
        entry.current = entry.current.saturating_add(delta).min(target);
        if entry.current >= target {
            entry.unlocked = true;
            true
        } else {
            false
        }
    }

    /// Return current progress for an achievement, or default progress if none
    /// has been recorded yet.
    pub fn progress_of(&self, id: &str) -> AchievementProgress {
        self.progress.get(id).copied().unwrap_or_default()
    }

    /// Number of unlocked achievements.
    pub fn unlocked_count(&self) -> usize {
        self.progress
            .values()
            .filter(|entry| entry.unlocked)
            .count()
    }

    /// Total number of achievements in the catalog.
    pub fn total_count(&self) -> usize {
        ACHIEVEMENTS.len()
    }

    /// Completion percentage in the range `0.0..=100.0`.
    pub fn completion_percent(&self) -> f32 {
        if ACHIEVEMENTS.is_empty() {
            return 0.0;
        }
        (self.unlocked_count() as f32 / ACHIEVEMENTS.len() as f32) * 100.0
    }

    /// Return definitions matching the active category and completion filters.
    pub fn filtered_defs(&self) -> Vec<&'static AchievementDef> {
        ACHIEVEMENTS
            .iter()
            .filter(|entry| {
                self.category_filter
                    .is_none_or(|category| entry.category == category)
            })
            .filter(|entry| {
                let unlocked = self.progress_of(entry.id).unlocked;
                if self.show_completed_only {
                    unlocked
                } else if self.hide_completed {
                    !unlocked
                } else {
                    true
                }
            })
            .collect()
    }

    /// Return the currently visible page of filtered definitions.
    pub fn visible_defs(&self) -> Vec<&'static AchievementDef> {
        self.filtered_defs()
            .into_iter()
            .skip(self.scroll_offset)
            .take(self.visible_count)
            .collect()
    }

    /// Scroll by `delta` rows, clamped to the filtered list bounds.
    pub fn scroll_by(&mut self, delta: i32) {
        let max_offset = self
            .filtered_defs()
            .len()
            .saturating_sub(self.visible_count);
        let next = self.scroll_offset as i64 + i64::from(delta);
        self.scroll_offset = next.clamp(0, max_offset as i64) as usize;
    }

    /// Toggle a category filter on or off and reset scrolling.
    pub fn toggle_category(&mut self, category: AchievementCategory) {
        if self.category_filter == Some(category) {
            self.category_filter = None;
        } else {
            self.category_filter = Some(category);
        }
        self.scroll_offset = 0;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn catalog_has_114_unique_ids() {
        assert_eq!(ACHIEVEMENTS.len(), 114);
        assert_eq!(AchievementsUiState::catalog().len(), 114);
        assert!(ACHIEVEMENTS.len() >= 104);

        let mut ids = HashSet::new();
        let mut icons = HashSet::new();
        for entry in ACHIEVEMENTS {
            assert!(
                ids.insert(entry.id),
                "duplicate achievement id {}",
                entry.id
            );
            assert!(!entry.id.is_empty());
            assert!(!entry.title.is_empty());
            assert!(!entry.description.is_empty());
            assert!(entry.target_progress >= 1);
            assert!(icons.insert(entry.icon_index));
        }
        assert_eq!(ids.len(), ACHIEVEMENTS.len());
        assert_eq!(icons.len(), ACHIEVEMENTS.len());
    }

    #[test]
    fn all_categories_and_labels_present() {
        let mut seen = HashSet::new();
        for entry in ACHIEVEMENTS {
            seen.insert(entry.category);
        }
        for category in AchievementCategory::ALL {
            assert!(seen.contains(&category));
            assert!(!category.label().is_empty());
        }
        assert_eq!(AchievementCategory::ALL.len(), 4);
        assert_eq!(AchievementCategory::Slayer.label(), "Slayer");
        assert_eq!(AchievementCategory::Collector.label(), "Collector");
        assert_eq!(AchievementCategory::Explorer.label(), "Explorer");
        assert_eq!(AchievementCategory::Challenger.label(), "Challenger");
    }

    #[test]
    fn catalog_contains_required_achievements() {
        let state = AchievementsUiState::new();
        for id in [
            "TIMBER",
            "BENCHED",
            "NO_HOBO",
            "OBTAIN_HAMMER",
            "OOO_SHINY",
            "HEART_BREAKER",
            "EYE_ON_YOU",
            "CHAMPION_OF_TERRARIA",
            "SUPREME_HELPER_MINION",
            "GET_ZENITH",
            "PURIFY_ENTIRE_WORLD",
            "RARE_ENCHANTMENT",
        ] {
            let entry = state.find(id).unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(entry.id, id);
        }
        assert!(state.find("NOT_A_REAL_ACHIEVEMENT").is_none());
    }

    #[test]
    fn default_state_and_new() {
        let state = AchievementsUiState::new();
        assert_eq!(state, AchievementsUiState::default());
        assert!(!state.open);
        assert_eq!(state.category_filter, None);
        assert!(!state.show_completed_only);
        assert!(!state.hide_completed);
        assert_eq!(state.scroll_offset, 0);
        assert_eq!(state.visible_count, 6);
        assert_eq!(state.selected_id, None);
        assert!(state.progress.is_empty());
        assert_eq!(state.unlocked_count(), 0);
        assert_eq!(state.total_count(), ACHIEVEMENTS.len());
        assert!(state.completion_percent().abs() < f32::EPSILON);
    }

    #[test]
    fn unlock_first_time_returns_true_then_false() {
        let mut state = AchievementsUiState::new();
        assert!(state.unlock("TIMBER"));
        assert!(!state.unlock("TIMBER"));
        assert!(!state.unlock("UNKNOWN_ID"));

        let entry = state.find("TIMBER").unwrap();
        let progress = state.progress_of("TIMBER");
        assert!(progress.unlocked);
        assert_eq!(progress.current, entry.target_progress);
        assert_eq!(state.unlocked_count(), 1);
    }

    #[test]
    fn add_progress_advances_and_unlocks() {
        let mut state = AchievementsUiState::new();
        let target = state.find("SUPREME_HELPER_MINION").unwrap().target_progress;
        assert_eq!(target, 200);

        assert!(!state.add_progress("SUPREME_HELPER_MINION", 25));
        assert_eq!(state.progress_of("SUPREME_HELPER_MINION").current, 25);
        assert!(!state.progress_of("SUPREME_HELPER_MINION").unlocked);

        assert!(!state.add_progress("SUPREME_HELPER_MINION", 0));
        assert_eq!(state.progress_of("SUPREME_HELPER_MINION").current, 25);

        assert!(state.add_progress("SUPREME_HELPER_MINION", 500));
        let progress = state.progress_of("SUPREME_HELPER_MINION");
        assert!(progress.unlocked);
        assert_eq!(progress.current, target);

        assert!(!state.add_progress("SUPREME_HELPER_MINION", 1));
        assert!(!state.add_progress("UNKNOWN_ID", 1));
        assert!(!state.progress.contains_key("UNKNOWN_ID"));
    }

    #[test]
    fn progress_of_returns_default_when_missing() {
        let state = AchievementsUiState::new();
        assert_eq!(
            state.progress_of("NOT_PRESENT"),
            AchievementProgress::default()
        );
        assert_eq!(state.progress_of("TIMBER"), AchievementProgress::default());
    }

    #[test]
    fn category_toggle_and_filtering() {
        let mut state = AchievementsUiState::new();
        let slayer_count = ACHIEVEMENTS
            .iter()
            .filter(|entry| entry.category == AchievementCategory::Slayer)
            .count();

        state.toggle_category(AchievementCategory::Slayer);
        assert_eq!(state.category_filter, Some(AchievementCategory::Slayer));
        assert_eq!(state.filtered_defs().len(), slayer_count);
        assert!(
            state
                .filtered_defs()
                .iter()
                .all(|entry| entry.category == AchievementCategory::Slayer)
        );

        state.scroll_by(2);
        state.toggle_category(AchievementCategory::Slayer);
        assert_eq!(state.category_filter, None);
        assert_eq!(state.scroll_offset, 0);
        assert_eq!(state.filtered_defs().len(), ACHIEVEMENTS.len());

        state.toggle_category(AchievementCategory::Challenger);
        assert_eq!(state.category_filter, Some(AchievementCategory::Challenger));
    }

    #[test]
    fn completion_filters() {
        let mut state = AchievementsUiState::new();
        assert!(state.unlock("TIMBER"));
        assert!(state.unlock("BENCHED"));
        assert!(state.unlock("EYE_ON_YOU"));

        state.show_completed_only = true;
        let completed = state.filtered_defs();
        assert_eq!(completed.len(), 3);
        assert!(
            completed
                .iter()
                .all(|entry| state.progress_of(entry.id).unlocked)
        );

        state.hide_completed = true;
        assert_eq!(state.filtered_defs().len(), 3);

        state.show_completed_only = false;
        let remaining = state.filtered_defs();
        assert_eq!(remaining.len(), ACHIEVEMENTS.len() - 3);
        assert!(
            remaining
                .iter()
                .all(|entry| !state.progress_of(entry.id).unlocked)
        );
    }

    #[test]
    fn visible_defs_and_scrolling() {
        let mut state = AchievementsUiState::new();
        assert_eq!(state.visible_defs().len(), 6);
        assert_eq!(state.visible_defs()[0].id, ACHIEVEMENTS[0].id);

        state.scroll_by(2);
        assert_eq!(state.scroll_offset, 2);
        assert_eq!(state.visible_defs().len(), 6);
        assert_eq!(state.visible_defs()[0].id, ACHIEVEMENTS[2].id);

        state.scroll_by(-10);
        assert_eq!(state.scroll_offset, 0);

        state.scroll_by(10_000);
        assert_eq!(state.scroll_offset, ACHIEVEMENTS.len() - 6);
        assert_eq!(state.visible_defs().len(), 6);
        assert_eq!(
            state.visible_defs()[0].id,
            ACHIEVEMENTS[ACHIEVEMENTS.len() - 6].id
        );
    }

    #[test]
    fn completion_percent_reaches_100() {
        let mut state = AchievementsUiState::new();
        for entry in ACHIEVEMENTS {
            assert!(state.unlock(entry.id));
        }
        assert_eq!(state.unlocked_count(), ACHIEVEMENTS.len());
        assert!((state.completion_percent() - 100.0).abs() < 0.001);
        assert!(state.progress_of("TIMBER").unlocked);
    }

    #[test]
    fn selected_id_and_scroll_clamping_with_filter() {
        let mut state = AchievementsUiState::new();
        state.selected_id = Some("TIMBER");
        assert_eq!(state.selected_id, Some("TIMBER"));

        state.toggle_category(AchievementCategory::Challenger);
        state.scroll_by(10_000);
        let filtered = state.filtered_defs();
        let max_offset = filtered.len().saturating_sub(state.visible_count);
        assert_eq!(state.scroll_offset, max_offset);
        assert_eq!(
            state.visible_defs().len(),
            filtered.len().min(state.visible_count)
        );

        state.visible_count = 0;
        state.scroll_by(10_000);
        assert_eq!(state.scroll_offset, filtered.len());
        assert!(state.visible_defs().is_empty());
    }
}
