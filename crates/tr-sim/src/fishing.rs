//! Vanilla fishing, catch pools, bobber state machine and Angler daily quests.
//!
//! Everything is deterministic and driven by an explicit [`FishingRng`].
//! Simulation code stays `no_std` with no third-party dependencies.

use tr_core::{ItemId, NpcId};

use crate::tiles::LiquidKind;

// ---------------------------------------------------------------------------
// Well-known identifiers
// ---------------------------------------------------------------------------

const fn item_id(raw: u16) -> ItemId {
    match ItemId::new(raw) {
        Ok(id) => id,
        Err(_) => panic!("invalid item id"),
    }
}

const fn npc_id(raw: u16) -> NpcId {
    match NpcId::new(raw) {
        Ok(id) => id,
        Err(_) => panic!("invalid npc id"),
    }
}

/// The Truffle Worm item.
pub const TRUFFLE_WORM: ItemId = item_id(2673);
/// Duke Fishron's NPC id, summoned when a Truffle Worm bites in the Ocean.
pub const DUKE_FISHRON: NpcId = npc_id(370);
/// Golden Fishing Rod awarded on the 30th Angler quest.
pub const GOLDEN_FISHING_ROD: ItemId = item_id(3487);

/// Junk items that can only be fished from tiny water ponds.
pub const JUNK_ITEMS: [u16; 3] = [2337, 2338, 2339];
/// Blood Moon fishing enemies.
pub const BLOOD_MOON_ENEMIES: [u16; 5] = [585, 586, 587, 588, 589];

// ---------------------------------------------------------------------------
// Deterministic PRNG
// ---------------------------------------------------------------------------

/// Deterministic SplitMix64 generator used for all fishing rolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FishingRng {
    state: u64,
}

impl FishingRng {
    /// Create a generator from an explicit seed. Any seed, including zero, is valid.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Advance and return the next 64-bit value (SplitMix64).
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Return the next 32-bit value.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Return a uniform float in `[0, 1)`.
    pub fn next_unit(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        bits as f32 / 16_777_216.0_f32
    }

    /// Return `true` with probability `probability`.
    pub fn chance(&mut self, probability: f32) -> bool {
        if probability <= 0.0 {
            false
        } else if probability >= 1.0 {
            true
        } else {
            self.next_unit() < probability
        }
    }

    /// Return a uniform integer in `[low, high)`.
    pub fn range_u32(&mut self, low: u32, high: u32) -> u32 {
        if high <= low {
            return low;
        }
        let span = u64::from(high - low);
        low + (self.next_u64() % span) as u32
    }

    /// Return a uniform index in `0..len` (zero when `len == 0`).
    pub fn choose_index(&mut self, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            (self.next_u64() % len as u64) as usize
        }
    }
}

// ---------------------------------------------------------------------------
// Environment and fishing power
// ---------------------------------------------------------------------------

/// Weather state affecting fishing power.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Weather {
    /// Clear skies.
    #[default]
    Clear,
    /// Cloudy skies (+10% fishing power).
    Cloudy,
    /// Rain (+20% fishing power).
    Rain,
}

/// Moon phase affecting fishing power.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoonPhase {
    /// Full moon: +10%.
    FullMoon,
    /// Gibbous moon: +5%.
    Gibbous,
    /// Quarter moon: neutral.
    #[default]
    Quarter,
    /// Crescent moon: -5%.
    Crescent,
    /// New moon: -10%.
    NewMoon,
}

/// Vertical world layer used by catch pools and Angler quests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FishingLayer {
    /// Floating sky lakes.
    Sky,
    /// Surface / sea level.
    #[default]
    Surface,
    /// Shallow underground.
    Underground,
    /// Deep cavern layer.
    Cavern,
    /// The Underworld.
    Underworld,
}

/// Biome used by catch pools, pond thresholds and Angler quests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FishingBiome {
    /// Forest / generic surface.
    #[default]
    Forest,
    /// Ocean (requires a 1000-tile pond for full power).
    Ocean,
    /// Jungle.
    Jungle,
    /// Snow / ice.
    Snow,
    /// Desert.
    Desert,
    /// Corruption.
    Corruption,
    /// Crimson.
    Crimson,
    /// Hallow.
    Hallow,
    /// Glowing Mushroom.
    Mushroom,
    /// Oasis.
    Oasis,
    /// Underworld.
    Underworld,
}

/// All inputs that feed fishing power, lava gating and catch selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FishingConditions {
    /// Fishing rod power.
    pub rod_power: u16,
    /// Bait power (also drives bait consumption chance).
    pub bait_power: u16,
    /// Bonus from fishing accessories (Angler Earring, Tackle Bag, etc.).
    pub equipment_bonus: i16,
    /// Fishing Potion (+15 power).
    pub fishing_potion: bool,
    /// Crate Potion (increases crate chance).
    pub crate_potion: bool,
    /// Sonar Potion (reveals the hooked catch while biting).
    pub sonar_potion: bool,
    /// Tipsy debuff (+5 power).
    pub tipsy: bool,
    /// Gummy Worm buff (+3 power).
    pub gummy_worm: bool,
    /// Chum count; clamped to `0..=3`.
    pub chum_count: u8,
    /// Time of day in minutes since midnight (`0..1440`).
    pub time_minutes: u16,
    /// Current weather.
    pub weather: Weather,
    /// Current moon phase.
    pub moon_phase: MoonPhase,
    /// Pond liquid kind.
    pub liquid: LiquidKind,
    /// Number of liquid tiles in the pond.
    pub pond_size: u32,
    /// Biome at the bobber.
    pub biome: FishingBiome,
    /// Layer at the bobber.
    pub layer: FishingLayer,
    /// Hotline Fishing Hook, Lavaproof Fishing Hook, or equivalent accessory.
    pub has_lava_fishing_gear: bool,
    /// Hell bait (or equivalent lava-capable bait).
    pub has_hell_bait: bool,
    /// Whether the world is in Hardmode.
    pub hardmode: bool,
    /// Whether a Blood Moon is active.
    pub blood_moon: bool,
}

impl Default for FishingConditions {
    fn default() -> Self {
        Self {
            rod_power: 1,
            bait_power: 0,
            equipment_bonus: 0,
            fishing_potion: false,
            crate_potion: false,
            sonar_potion: false,
            tipsy: false,
            gummy_worm: false,
            chum_count: 0,
            time_minutes: 420,
            weather: Weather::Clear,
            moon_phase: MoonPhase::Quarter,
            liquid: LiquidKind::Water,
            pond_size: 300,
            biome: FishingBiome::Forest,
            layer: FishingLayer::Surface,
            has_lava_fishing_gear: false,
            has_hell_bait: false,
            hardmode: false,
            blood_moon: false,
        }
    }
}

/// Chum bonus for 0..=3 chum; larger values clamp to 3.
pub const fn chum_bonus(chum_count: u8) -> i16 {
    match chum_count {
        0 => 0,
        1 => 11,
        2 => 17,
        _ => 20,
    }
}

/// Time-of-day multiplier: dawn (4:30-6:00) and dusk (18:00-19:30) give +30%;
/// late morning (9:00-15:00) and night (21:18-2:18) give -20%.
pub fn time_of_day_modifier(time_minutes: u16) -> f32 {
    let t = time_minutes % 1440;
    let dawn_or_dusk = (270..360).contains(&t) || (1080..1170).contains(&t);
    let midday_or_night = (540..900).contains(&t) || !(138..1278).contains(&t);
    if dawn_or_dusk {
        1.30
    } else if midday_or_night {
        0.80
    } else {
        1.0
    }
}

/// Multiplier from moon phase.
pub const fn moon_phase_modifier(phase: MoonPhase) -> f32 {
    match phase {
        MoonPhase::FullMoon => 1.10,
        MoonPhase::Gibbous => 1.05,
        MoonPhase::Quarter => 1.0,
        MoonPhase::Crescent => 0.95,
        MoonPhase::NewMoon => 0.90,
    }
}

/// Multiplier from weather.
pub const fn weather_modifier(weather: Weather) -> f32 {
    match weather {
        Weather::Clear => 1.0,
        Weather::Cloudy => 1.10,
        Weather::Rain => 1.20,
    }
}

/// Pond size needed for full fishing power: 300 water, 1000 ocean water,
/// 50 honey (lava and shimmer use the 300 baseline).
pub const fn required_pond_size(cond: &FishingConditions) -> u32 {
    match cond.liquid {
        LiquidKind::Water => {
            if matches!(cond.biome, FishingBiome::Ocean) {
                1000
            } else {
                300
            }
        }
        LiquidKind::Honey => 50,
        LiquidKind::Lava | LiquidKind::Shimmer => 300,
        LiquidKind::None => 0,
    }
}

/// Power multiplier from pond size. Ponds smaller than the required size scale
/// linearly from 0.5x (empty) to 1.0x (full).
pub fn pond_size_factor(cond: &FishingConditions) -> f32 {
    let required = required_pond_size(cond);
    if required == 0 {
        return 1.0;
    }
    if cond.pond_size == 0 {
        return 0.0;
    }
    let ratio = cond.pond_size as f32 / required as f32;
    if ratio >= 1.0 { 1.0 } else { 0.5 + 0.5 * ratio }
}

/// Water ponds smaller than 75 tiles can yield junk.
pub const fn allows_junk(cond: &FishingConditions) -> bool {
    matches!(cond.liquid, LiquidKind::Water) && cond.pond_size < 75
}

/// Whether the conditions allow fishing in lava.
pub const fn lava_fishing_allowed(cond: &FishingConditions) -> bool {
    !matches!(cond.liquid, LiquidKind::Lava) || cond.has_lava_fishing_gear || cond.has_hell_bait
}

/// Validate lava fishing access, returning [`FishingError::LavaRequiresGear`]
/// when lava is present without a lava rod/accessory or hell bait.
pub const fn validate_lava(cond: &FishingConditions) -> Result<(), FishingError> {
    if lava_fishing_allowed(cond) {
        Ok(())
    } else {
        Err(FishingError::LavaRequiresGear)
    }
}

/// Compute total fishing power from rod, bait, consumables, environment and
/// pond size. Crate and Sonar potions are handled by their own subsystems.
pub fn compute_fishing_power(cond: &FishingConditions) -> f32 {
    let mut additive =
        f32::from(cond.rod_power) + f32::from(cond.bait_power) + f32::from(cond.equipment_bonus);
    if cond.fishing_potion {
        additive += 15.0;
    }
    if cond.tipsy {
        additive += 5.0;
    }
    if cond.gummy_worm {
        additive += 3.0;
    }
    additive += f32::from(chum_bonus(cond.chum_count));

    let multiplier = time_of_day_modifier(cond.time_minutes)
        * weather_modifier(cond.weather)
        * moon_phase_modifier(cond.moon_phase)
        * pond_size_factor(cond);

    (additive * multiplier).max(0.0)
}

/// Probability that a cast yields a crate.
pub fn crate_chance(cond: &FishingConditions) -> f32 {
    if cond.crate_potion { 0.10 } else { 0.05 }
}

// ---------------------------------------------------------------------------
// Catch outcomes and pools
// ---------------------------------------------------------------------------

/// Rarity label attached to caught items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CatchRarity {
    /// Trash item.
    Junk,
    /// Common fish.
    Common,
    /// Uncommon fish.
    Uncommon,
    /// Rare fish or crate.
    Rare,
    /// Very rare catch.
    VeryRare,
    /// Legendary / boss or special enemy.
    Legendary,
    /// Angler quest fish.
    Quest,
}

/// Result of resolving a hooked catch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchOutcome {
    /// Ordinary item with stack size and rarity.
    Item {
        /// Item id.
        id: ItemId,
        /// Stack size.
        stack: u16,
        /// Rarity label.
        rarity: CatchRarity,
    },
    /// Active Angler quest fish.
    QuestFish(ItemId),
    /// Biome crate.
    Crate(ItemId),
    /// Blood Moon fishing enemy.
    BloodMoonEnemy(NpcId),
    /// Boss summon catch (Truffle Worm -> Duke Fishron).
    BossSummon(NpcId),
    /// Junk from a tiny water pond.
    Junk(ItemId),
}

impl CatchOutcome {
    /// Rarity label for this outcome.
    pub const fn rarity(self) -> CatchRarity {
        match self {
            Self::Item { rarity, .. } => rarity,
            Self::QuestFish(_) => CatchRarity::Quest,
            Self::Crate(_) => CatchRarity::Rare,
            Self::BloodMoonEnemy(_) | Self::BossSummon(_) => CatchRarity::Legendary,
            Self::Junk(_) => CatchRarity::Junk,
        }
    }

    /// Item id for item-like outcomes.
    pub const fn item_id(self) -> Option<ItemId> {
        match self {
            Self::Item { id, .. } | Self::QuestFish(id) | Self::Crate(id) | Self::Junk(id) => {
                Some(id)
            }
            Self::BloodMoonEnemy(_) | Self::BossSummon(_) => None,
        }
    }
}

const L_SKY: u8 = 1 << 0;
const L_SURFACE: u8 = 1 << 1;
const L_UNDERGROUND: u8 = 1 << 2;
const L_CAVERN: u8 = 1 << 3;
const L_UNDERWORLD: u8 = 1 << 4;
const L_ALL: u8 = L_SKY | L_SURFACE | L_UNDERGROUND | L_CAVERN | L_UNDERWORLD;

const fn layer_bit(layer: FishingLayer) -> u8 {
    match layer {
        FishingLayer::Sky => L_SKY,
        FishingLayer::Surface => L_SURFACE,
        FishingLayer::Underground => L_UNDERGROUND,
        FishingLayer::Cavern => L_CAVERN,
        FishingLayer::Underworld => L_UNDERWORLD,
    }
}

#[derive(Clone, Copy)]
struct PoolEntry {
    item: u16,
    stack: u16,
    rarity: CatchRarity,
    weight: u32,
    layers: u8,
}

const fn entry(item: u16, stack: u16, rarity: CatchRarity, weight: u32, layers: u8) -> PoolEntry {
    PoolEntry {
        item,
        stack,
        rarity,
        weight,
        layers,
    }
}

const FOREST_POOL: [PoolEntry; 9] = [
    entry(2300, 1, CatchRarity::Common, 30, L_ALL), // Bass
    entry(
        2306,
        1,
        CatchRarity::Common,
        20,
        L_SURFACE | L_UNDERGROUND | L_CAVERN,
    ), // Trout
    entry(2305, 1, CatchRarity::Uncommon, 10, L_SURFACE), // Salmon
    entry(2302, 1, CatchRarity::Uncommon, 6, L_SURFACE), // Goldfish
    entry(2320, 1, CatchRarity::Uncommon, 12, L_SKY), // Skyfish
    entry(2308, 1, CatchRarity::Uncommon, 10, L_UNDERGROUND | L_CAVERN), // Armored Cavefish
    entry(2309, 1, CatchRarity::Uncommon, 8, L_CAVERN), // Specular Fish
    entry(2310, 1, CatchRarity::Rare, 3, L_CAVERN), // Prismite
    entry(2311, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Crystal Fish
];

const OCEAN_POOL: [PoolEntry; 7] = [
    entry(2300, 1, CatchRarity::Common, 15, L_ALL), // Bass
    entry(2301, 1, CatchRarity::Common, 25, L_SURFACE | L_UNDERGROUND), // Flounder
    entry(2303, 1, CatchRarity::Common, 20, L_SURFACE), // Tuna
    entry(2304, 1, CatchRarity::Uncommon, 12, L_SURFACE), // Red Snapper
    entry(2305, 1, CatchRarity::Uncommon, 8, L_SURFACE | L_UNDERGROUND), // Salmon
    entry(2312, 1, CatchRarity::Rare, 4, L_SURFACE), // Swordfish
    entry(2313, 1, CatchRarity::VeryRare, 1, L_SURFACE), // Marlin
];

const JUNGLE_POOL: [PoolEntry; 6] = [
    entry(2300, 1, CatchRarity::Common, 18, L_ALL), // Bass
    entry(2314, 1, CatchRarity::Common, 24, L_ALL), // Neon Tetra
    entry(2315, 1, CatchRarity::Uncommon, 14, L_UNDERGROUND | L_CAVERN), // Double Cod
    entry(2316, 1, CatchRarity::Rare, 6, L_SURFACE | L_UNDERGROUND), // Variegated Lardfish
    entry(2317, 1, CatchRarity::Rare, 3, L_CAVERN), // Jungle Catfish
    entry(2318, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Derpfish
];

const SNOW_POOL: [PoolEntry; 6] = [
    entry(2300, 1, CatchRarity::Common, 15, L_ALL), // Bass
    entry(2301, 1, CatchRarity::Common, 18, L_SURFACE | L_UNDERGROUND), // Flounder
    entry(2319, 1, CatchRarity::Common, 22, L_ALL), // Atlantic Cod
    entry(2305, 1, CatchRarity::Uncommon, 10, L_SURFACE | L_CAVERN), // Salmon
    entry(2321, 1, CatchRarity::Rare, 4, L_SURFACE | L_UNDERGROUND), // Tundra Bass
    entry(2322, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Frozen Fish
];

const DESERT_POOL: [PoolEntry; 5] = [
    entry(2300, 1, CatchRarity::Common, 18, L_ALL), // Bass
    entry(2301, 1, CatchRarity::Common, 22, L_SURFACE | L_UNDERGROUND), // Flounder
    entry(2323, 1, CatchRarity::Uncommon, 14, L_SURFACE | L_CAVERN), // Rockfish
    entry(2324, 1, CatchRarity::Rare, 4, L_SURFACE), // Flamelash Fish
    entry(2325, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Sand Shark
];

const OASIS_POOL: [PoolEntry; 4] = [
    entry(2300, 1, CatchRarity::Common, 18, L_ALL), // Bass
    entry(2323, 1, CatchRarity::Common, 20, L_SURFACE | L_UNDERGROUND), // Rockfish
    entry(2326, 1, CatchRarity::Uncommon, 12, L_SURFACE), // Oasis Fish
    entry(2327, 1, CatchRarity::Rare, 4, L_SURFACE), // Mirage Fish
];

const CORRUPTION_POOL: [PoolEntry; 5] = [
    entry(2300, 1, CatchRarity::Common, 15, L_ALL), // Bass
    entry(2328, 1, CatchRarity::Common, 22, L_ALL), // Ebonkoi
    entry(
        2329,
        1,
        CatchRarity::Uncommon,
        14,
        L_SURFACE | L_UNDERGROUND,
    ), // Cursed Fish
    entry(2330, 1, CatchRarity::Rare, 5, L_SURFACE | L_CAVERN), // Toxikarp
    entry(2331, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Corrupt Crate Fish
];

const CRIMSON_POOL: [PoolEntry; 5] = [
    entry(2300, 1, CatchRarity::Common, 15, L_ALL), // Bass
    entry(2332, 1, CatchRarity::Common, 22, L_ALL), // Crimson Tigerfish
    entry(
        2333,
        1,
        CatchRarity::Uncommon,
        14,
        L_SURFACE | L_UNDERGROUND,
    ), // Hemofish
    entry(2334, 1, CatchRarity::Rare, 5, L_SURFACE | L_CAVERN), // Bladefish
    entry(2335, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Bloodfish
];

const HALLOW_POOL: [PoolEntry; 5] = [
    entry(2300, 1, CatchRarity::Common, 15, L_ALL), // Bass
    entry(2336, 1, CatchRarity::Common, 20, L_ALL), // Prismite
    entry(
        2337,
        1,
        CatchRarity::Uncommon,
        15,
        L_SURFACE | L_UNDERGROUND,
    ), // Hallowfish
    entry(2338, 1, CatchRarity::Rare, 5, L_SURFACE | L_CAVERN), // Rainbow Fish
    entry(2339, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Unicorn Fish
];

const MUSHROOM_POOL: [PoolEntry; 4] = [
    entry(2340, 1, CatchRarity::Common, 24, L_ALL), // Glowing Mushroom Fish
    entry(
        2341,
        1,
        CatchRarity::Uncommon,
        14,
        L_SURFACE | L_UNDERGROUND,
    ), // Mushroom Fish
    entry(2342, 1, CatchRarity::Rare, 5, L_UNDERGROUND | L_CAVERN), // Fungal Fish
    entry(2343, 1, CatchRarity::VeryRare, 1, L_CAVERN), // Sporefish
];

const UNDERWORLD_POOL: [PoolEntry; 4] = [
    entry(2344, 1, CatchRarity::Common, 24, L_ALL), // Obsidifish
    entry(2345, 1, CatchRarity::Uncommon, 16, L_ALL), // Flarefin Koi
    entry(2346, 1, CatchRarity::Rare, 6, L_UNDERWORLD), // Hellfish
    entry(2347, 1, CatchRarity::VeryRare, 1, L_UNDERWORLD), // Lava Fish
];

const LAVA_POOL: [PoolEntry; 3] = [
    entry(2344, 1, CatchRarity::Common, 30, L_ALL), // Obsidifish
    entry(2345, 1, CatchRarity::Uncommon, 18, L_ALL), // Flarefin Koi
    entry(2347, 1, CatchRarity::Rare, 4, L_ALL),    // Lava Fish
];

fn biome_pool(biome: FishingBiome) -> &'static [PoolEntry] {
    match biome {
        FishingBiome::Forest => &FOREST_POOL,
        FishingBiome::Ocean => &OCEAN_POOL,
        FishingBiome::Jungle => &JUNGLE_POOL,
        FishingBiome::Snow => &SNOW_POOL,
        FishingBiome::Desert => &DESERT_POOL,
        FishingBiome::Corruption => &CORRUPTION_POOL,
        FishingBiome::Crimson => &CRIMSON_POOL,
        FishingBiome::Hallow => &HALLOW_POOL,
        FishingBiome::Mushroom => &MUSHROOM_POOL,
        FishingBiome::Oasis => &OASIS_POOL,
        FishingBiome::Underworld => &UNDERWORLD_POOL,
    }
}

fn select_from_pool(pool: &[PoolEntry], layer: FishingLayer, rng: &mut FishingRng) -> CatchOutcome {
    let bit = layer_bit(layer);
    let mut total = 0_u32;
    let mut fallback: Option<PoolEntry> = None;
    for e in pool {
        if e.layers & bit != 0 {
            total += e.weight;
            fallback = Some(*e);
        }
    }
    if total == 0 {
        // Every pool has an L_ALL entry, but stay defensive.
        if let Some(e) = pool.first() {
            return CatchOutcome::Item {
                id: item_id(e.item),
                stack: e.stack,
                rarity: e.rarity,
            };
        }
        return CatchOutcome::Junk(item_id(JUNK_ITEMS[0]));
    }

    let mut roll = rng.range_u32(0, total);
    for e in pool {
        if e.layers & bit == 0 {
            continue;
        }
        if roll < e.weight {
            return CatchOutcome::Item {
                id: item_id(e.item),
                stack: e.stack,
                rarity: e.rarity,
            };
        }
        roll -= e.weight;
    }

    match fallback {
        Some(e) => CatchOutcome::Item {
            id: item_id(e.item),
            stack: e.stack,
            rarity: e.rarity,
        },
        None => CatchOutcome::Junk(item_id(JUNK_ITEMS[0])),
    }
}

fn crate_for(cond: &FishingConditions) -> ItemId {
    let raw = match cond.biome {
        FishingBiome::Forest => {
            if cond.hardmode {
                2335 // Iron Crate
            } else {
                2334 // Wooden Crate
            }
        }
        FishingBiome::Ocean => 5003,      // Seaside Crate
        FishingBiome::Jungle => 3980,     // Jungle Crate
        FishingBiome::Snow => 3979,       // Boreal Crate
        FishingBiome::Desert => 4407,     // Desert Crate
        FishingBiome::Corruption => 3981, // Corrupt Crate
        FishingBiome::Crimson => 3982,    // Crimson Crate
        FishingBiome::Hallow => 4876,     // Hallowed Crate
        FishingBiome::Mushroom => 2335,   // Iron Crate
        FishingBiome::Oasis => 4407,      // Desert Crate
        FishingBiome::Underworld => 2336, // Golden Crate
    };
    item_id(raw)
}

/// Roll a catch for `conditions`, optionally including an active Angler quest.
pub fn roll_catch_with_quest(
    cond: &FishingConditions,
    quest: Option<&AnglerQuest>,
    rng: &mut FishingRng,
) -> CatchOutcome {
    if matches!(cond.liquid, LiquidKind::None) || cond.pond_size == 0 {
        return CatchOutcome::Junk(item_id(JUNK_ITEMS[0]));
    }

    if matches!(cond.liquid, LiquidKind::Lava) {
        return select_from_pool(&LAVA_POOL, cond.layer, rng);
    }

    if cond.blood_moon
        && matches!(cond.liquid, LiquidKind::Water)
        && matches!(cond.layer, FishingLayer::Surface)
        && rng.chance(0.25)
    {
        let idx = rng.choose_index(BLOOD_MOON_ENEMIES.len());
        return CatchOutcome::BloodMoonEnemy(npc_id(BLOOD_MOON_ENEMIES[idx]));
    }

    if matches!(cond.liquid, LiquidKind::Water)
        && matches!(cond.biome, FishingBiome::Ocean)
        && rng.chance(0.05)
    {
        return CatchOutcome::BossSummon(DUKE_FISHRON);
    }

    if let Some(q) = quest {
        if q.matches(cond) && rng.chance(0.125) {
            return CatchOutcome::QuestFish(q.fish_item);
        }
    }

    if rng.chance(crate_chance(cond)) {
        return CatchOutcome::Crate(crate_for(cond));
    }

    if allows_junk(cond) && rng.chance(0.25) {
        let idx = rng.choose_index(JUNK_ITEMS.len());
        return CatchOutcome::Junk(item_id(JUNK_ITEMS[idx]));
    }

    let pool: &[PoolEntry] = if matches!(cond.layer, FishingLayer::Underworld) {
        &UNDERWORLD_POOL
    } else {
        biome_pool(cond.biome)
    };
    select_from_pool(pool, cond.layer, rng)
}

/// Roll a catch without an active Angler quest.
pub fn roll_catch(cond: &FishingConditions, rng: &mut FishingRng) -> CatchOutcome {
    roll_catch_with_quest(cond, None, rng)
}

// ---------------------------------------------------------------------------
// Bobber state machine
// ---------------------------------------------------------------------------

/// Ticks spent in the casting animation.
pub const CAST_TICKS: u32 = 20;
/// Ticks the player has to reel in after a bite.
pub const BITE_WINDOW_TICKS: u32 = 60;
/// Ticks spent in the reeling animation before returning to idle.
pub const REEL_TICKS: u32 = 12;

/// Bobber lifecycle state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BobberState {
    /// No cast in progress.
    #[default]
    Idle,
    /// Casting animation in flight.
    Casting {
        /// Remaining animation ticks.
        remaining_ticks: u32,
    },
    /// Bobber floating; waiting for a bite.
    Waiting,
    /// Fish is biting; reel in before `remaining_ticks` expires.
    Biting {
        /// Ticks left to reel in.
        remaining_ticks: u32,
        /// Catch that will be landed if reeled in now.
        pending_catch: CatchOutcome,
    },
    /// Reeling animation.
    Reeling,
}

/// Errors from fishing actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FishingError {
    /// Action requires the bobber to be idle.
    NotIdle,
    /// Action requires the bobber to be biting.
    NotBiting,
    /// No liquid at the bobber.
    NoLiquid,
    /// Pond has no liquid tiles.
    EmptyPond,
    /// Rod has zero fishing power.
    NoRod,
    /// Lava fishing requires a lava rod/accessory or hell bait.
    LavaRequiresGear,
    /// No active Angler quest.
    NoActiveQuest,
    /// Daily quest already turned in.
    AlreadyCompletedToday,
    /// Fish does not match the active Angler quest.
    WrongFish {
        /// Quest fish expected.
        expected: ItemId,
        /// Fish handed in.
        got: ItemId,
    },
    /// Conditions do not match the active quest's biome/layer/hardmode.
    InvalidQuestLocation,
}

/// Events emitted by stepping a [`FishingSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FishingEvent {
    /// Cast finished, bobber now waiting.
    Waiting,
    /// Fish started biting.
    Biting,
    /// Bite window expired.
    Missed,
    /// Reel animation finished and bobber returned to idle.
    ReturnedToIdle,
}

/// Result of a successful reel-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReelResult {
    /// Caught outcome.
    pub outcome: CatchOutcome,
    /// Whether the bait was consumed.
    pub bait_consumed: bool,
}

/// Chance that bait is consumed on a reel-in: `1 / (1 + bait_power / 6)`,
/// reduced by 25% when a Tackle Box is active.
pub fn bait_consumption_chance(bait_power: u16, tackle_box: bool) -> f32 {
    let base = 1.0 / (1.0 + f32::from(bait_power) / 6.0);
    if tackle_box { base * 0.75 } else { base }
}

fn roll_bite_delay(power: f32, rng: &mut FishingRng) -> u32 {
    let base = rng.range_u32(60, 241);
    let safe_power = if power < 1.0 { 1.0 } else { power };
    let scale = (300.0 / safe_power).clamp(0.5, 3.0);
    ((base as f32) * scale) as u32
}

/// Full fishing session with bobber state, deterministic RNG and pending catch.
#[derive(Clone, Debug)]
pub struct FishingSession {
    state: BobberState,
    conditions: FishingConditions,
    tackle_box: bool,
    active_quest: Option<AnglerQuest>,
    rng: FishingRng,
    wait_ticks: u32,
    reeling_ticks: u32,
    pending_catch: Option<CatchOutcome>,
}

impl FishingSession {
    /// Create a session with the given conditions and RNG seed.
    pub fn new(conditions: FishingConditions, seed: u64) -> Self {
        Self {
            state: BobberState::Idle,
            conditions,
            tackle_box: false,
            active_quest: None,
            rng: FishingRng::new(seed),
            wait_ticks: 0,
            reeling_ticks: 0,
            pending_catch: None,
        }
    }

    /// Create a session with Tackle Box bait preservation enabled.
    pub fn with_tackle_box(conditions: FishingConditions, tackle_box: bool, seed: u64) -> Self {
        let mut session = Self::new(conditions, seed);
        session.tackle_box = tackle_box;
        session
    }

    /// Set the active Angler quest used by catch rolls.
    pub fn set_active_quest(&mut self, quest: Option<AnglerQuest>) {
        self.active_quest = quest;
    }

    /// Current bobber state.
    pub const fn state(&self) -> BobberState {
        self.state
    }

    /// Conditions used by this session.
    pub const fn conditions(&self) -> &FishingConditions {
        &self.conditions
    }

    /// Compute current fishing power.
    pub fn fishing_power(&self) -> f32 {
        compute_fishing_power(&self.conditions)
    }

    /// Start a cast. Requires an idle bobber, a rod with power, liquid, a
    /// non-empty pond and valid lava access.
    pub fn cast(&mut self) -> Result<(), FishingError> {
        if !matches!(self.state, BobberState::Idle) {
            return Err(FishingError::NotIdle);
        }
        if self.conditions.rod_power == 0 {
            return Err(FishingError::NoRod);
        }
        if matches!(self.conditions.liquid, LiquidKind::None) {
            return Err(FishingError::NoLiquid);
        }
        if self.conditions.pond_size == 0 {
            return Err(FishingError::EmptyPond);
        }
        validate_lava(&self.conditions)?;

        self.pending_catch = Some(roll_catch_with_quest(
            &self.conditions,
            self.active_quest.as_ref(),
            &mut self.rng,
        ));
        self.wait_ticks = 0;
        self.state = BobberState::Casting {
            remaining_ticks: CAST_TICKS,
        };
        Ok(())
    }

    /// Advance the bobber state machine by one tick.
    pub fn step(&mut self) -> Option<FishingEvent> {
        match self.state {
            BobberState::Idle => None,
            BobberState::Casting { remaining_ticks } => {
                let remaining = remaining_ticks.saturating_sub(1);
                if remaining == 0 {
                    let power = compute_fishing_power(&self.conditions);
                    self.wait_ticks = roll_bite_delay(power, &mut self.rng);
                    self.state = BobberState::Waiting;
                    Some(FishingEvent::Waiting)
                } else {
                    self.state = BobberState::Casting {
                        remaining_ticks: remaining,
                    };
                    None
                }
            }
            BobberState::Waiting => {
                if self.wait_ticks <= 1 {
                    self.wait_ticks = 0;
                    let pending = match self.pending_catch.take() {
                        Some(catch) => catch,
                        None => roll_catch_with_quest(
                            &self.conditions,
                            self.active_quest.as_ref(),
                            &mut self.rng,
                        ),
                    };
                    self.state = BobberState::Biting {
                        remaining_ticks: BITE_WINDOW_TICKS,
                        pending_catch: pending,
                    };
                    Some(FishingEvent::Biting)
                } else {
                    self.wait_ticks -= 1;
                    None
                }
            }
            BobberState::Biting {
                remaining_ticks,
                pending_catch,
            } => {
                if remaining_ticks <= 1 {
                    self.state = BobberState::Idle;
                    self.pending_catch = None;
                    Some(FishingEvent::Missed)
                } else {
                    self.state = BobberState::Biting {
                        remaining_ticks: remaining_ticks - 1,
                        pending_catch,
                    };
                    None
                }
            }
            BobberState::Reeling => {
                let remaining = self.reeling_ticks.saturating_sub(1);
                if remaining == 0 {
                    self.reeling_ticks = 0;
                    self.state = BobberState::Idle;
                    Some(FishingEvent::ReturnedToIdle)
                } else {
                    self.reeling_ticks = remaining;
                    None
                }
            }
        }
    }

    /// Step until the bobber reaches `Waiting` or `Biting`, returning the
    /// total ticks advanced.
    pub fn step_until_biting(&mut self, max_ticks: u32) -> Option<u32> {
        for tick in 1..=max_ticks {
            self.step();
            if matches!(self.state, BobberState::Biting { .. }) {
                return Some(tick);
            }
        }
        None
    }

    /// Preview the hooked catch when Sonar Potion is active and the bobber is
    /// currently biting.
    pub fn sonar_preview(&self) -> Option<CatchOutcome> {
        if !self.conditions.sonar_potion {
            return None;
        }
        match self.state {
            BobberState::Biting { pending_catch, .. } => Some(pending_catch),
            _ => None,
        }
    }

    /// Reel in a biting fish. Consumes bait according to
    /// [`bait_consumption_chance`], transitions to `Reeling`, and returns the
    /// landed outcome.
    pub fn reel_in(&mut self) -> Result<ReelResult, FishingError> {
        let pending = match self.state {
            BobberState::Biting { pending_catch, .. } => pending_catch,
            _ => return Err(FishingError::NotBiting),
        };
        let chance = bait_consumption_chance(self.conditions.bait_power, self.tackle_box);
        let bait_consumed = self.rng.chance(chance);
        self.pending_catch = None;
        self.reeling_ticks = REEL_TICKS;
        self.state = BobberState::Reeling;
        Ok(ReelResult {
            outcome: pending,
            bait_consumed,
        })
    }

    /// Cancel any cast and return the bobber to idle.
    pub fn reset(&mut self) {
        self.state = BobberState::Idle;
        self.wait_ticks = 0;
        self.reeling_ticks = 0;
        self.pending_catch = None;
    }
}

// ---------------------------------------------------------------------------
// Angler daily quests
// ---------------------------------------------------------------------------

/// An Angler quest fish definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnglerQuest {
    /// Display name.
    pub name: &'static str,
    /// Fish item required for turn-in.
    pub fish_item: ItemId,
    /// Biome where the fish can be caught.
    pub biome: FishingBiome,
    /// Required layer, or `None` for any layer.
    pub layer: Option<FishingLayer>,
    /// Whether Hardmode is required.
    pub hardmode: bool,
}

impl AnglerQuest {
    /// Whether `cond` satisfies this quest's biome, layer, Hardmode and water
    /// requirements.
    pub fn matches(&self, cond: &FishingConditions) -> bool {
        let layer_ok = match self.layer {
            Some(layer) => layer == cond.layer,
            None => true,
        };
        matches!(cond.liquid, LiquidKind::Water)
            && cond.biome == self.biome
            && layer_ok
            && (!self.hardmode || cond.hardmode)
    }
}

const fn quest(
    raw_fish: u16,
    name: &'static str,
    biome: FishingBiome,
    layer: Option<FishingLayer>,
    hardmode: bool,
) -> AnglerQuest {
    AnglerQuest {
        name,
        fish_item: item_id(raw_fish),
        biome,
        layer,
        hardmode,
    }
}

/// Vanilla-style Angler quest fish catalog with biome/layer/Hardmode gates.
pub const ANGLER_QUESTS: [AnglerQuest; 30] = [
    quest(
        2450,
        "Amanita Fungifin",
        FishingBiome::Mushroom,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2451,
        "Batfish",
        FishingBiome::Forest,
        Some(FishingLayer::Cavern),
        false,
    ),
    quest(
        2452,
        "Bumblebee Tuna",
        FishingBiome::Jungle,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2453,
        "Catfish",
        FishingBiome::Jungle,
        Some(FishingLayer::Underground),
        false,
    ),
    quest(
        2454,
        "Cloudfish",
        FishingBiome::Forest,
        Some(FishingLayer::Sky),
        false,
    ),
    quest(2455, "Cursedfish", FishingBiome::Corruption, None, false),
    quest(
        2456,
        "Dirtfish",
        FishingBiome::Forest,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2457,
        "Dwarf Cichlid",
        FishingBiome::Forest,
        Some(FishingLayer::Cavern),
        false,
    ),
    quest(
        2458,
        "Dynamite Fish",
        FishingBiome::Forest,
        Some(FishingLayer::Cavern),
        true,
    ),
    quest(
        2459,
        "Eater of Plankton",
        FishingBiome::Corruption,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2460,
        "Fallen Starfish",
        FishingBiome::Forest,
        Some(FishingLayer::Sky),
        false,
    ),
    quest(
        2461,
        "Fishotron",
        FishingBiome::Forest,
        Some(FishingLayer::Cavern),
        true,
    ),
    quest(
        2462,
        "Guide Voodoo Fish",
        FishingBiome::Underworld,
        Some(FishingLayer::Underworld),
        true,
    ),
    quest(
        2463,
        "Harpyfish",
        FishingBiome::Forest,
        Some(FishingLayer::Sky),
        false,
    ),
    quest(
        2464,
        "Hungerfish",
        FishingBiome::Crimson,
        Some(FishingLayer::Underground),
        true,
    ),
    quest(
        2465,
        "Ichorfish",
        FishingBiome::Crimson,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2466,
        "Jewelfish",
        FishingBiome::Forest,
        Some(FishingLayer::Underground),
        false,
    ),
    quest(
        2467,
        "Mirage Fish",
        FishingBiome::Desert,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2468,
        "Mutant Flinxfin",
        FishingBiome::Snow,
        Some(FishingLayer::Cavern),
        true,
    ),
    quest(
        2469,
        "Pengfish",
        FishingBiome::Snow,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2470,
        "Pixiefish",
        FishingBiome::Hallow,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2471,
        "Spiderfish",
        FishingBiome::Forest,
        Some(FishingLayer::Underground),
        false,
    ),
    quest(
        2472,
        "Tundra Trout",
        FishingBiome::Snow,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2473,
        "Unicorn Fish",
        FishingBiome::Hallow,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2474,
        "Wyverntail",
        FishingBiome::Forest,
        Some(FishingLayer::Sky),
        true,
    ),
    quest(
        2475,
        "Zombie Fish",
        FishingBiome::Forest,
        Some(FishingLayer::Surface),
        true,
    ),
    quest(
        2476,
        "Slimefish",
        FishingBiome::Forest,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2477,
        "Tropical Barracuda",
        FishingBiome::Ocean,
        Some(FishingLayer::Surface),
        false,
    ),
    quest(
        2478,
        "Fish of Thor",
        FishingBiome::Hallow,
        Some(FishingLayer::Sky),
        true,
    ),
    quest(
        2479,
        "Bunnyfish",
        FishingBiome::Forest,
        Some(FishingLayer::Surface),
        false,
    ),
];

/// Angler milestone turned in at 5/10/15/20/25/30 completed quests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnglerMilestone {
    /// 5 quests.
    Five,
    /// 10 quests.
    Ten,
    /// 15 quests.
    Fifteen,
    /// 20 quests.
    Twenty,
    /// 25 quests.
    TwentyFive,
    /// 30 quests (Golden Fishing Rod).
    Thirty,
}

impl AnglerMilestone {
    /// Milestone reached at `count`, if any.
    pub const fn from_count(count: u32) -> Option<Self> {
        match count {
            5 => Some(Self::Five),
            10 => Some(Self::Ten),
            15 => Some(Self::Fifteen),
            20 => Some(Self::Twenty),
            25 => Some(Self::TwentyFive),
            30 => Some(Self::Thirty),
            _ => None,
        }
    }

    /// Required completed quest count.
    pub const fn count(self) -> u32 {
        match self {
            Self::Five => 5,
            Self::Ten => 10,
            Self::Fifteen => 15,
            Self::Twenty => 20,
            Self::TwentyFive => 25,
            Self::Thirty => 30,
        }
    }

    /// Guaranteed milestone reward.
    pub const fn reward(self) -> MilestoneReward {
        match self {
            Self::Five => MilestoneReward {
                name: "Angler Hat",
                item: item_id(2427),
            },
            Self::Ten => MilestoneReward {
                name: "Angler Vest",
                item: item_id(2428),
            },
            Self::Fifteen => MilestoneReward {
                name: "Angler Pants",
                item: item_id(2429),
            },
            Self::Twenty => MilestoneReward {
                name: "Angler Earring",
                item: item_id(3531),
            },
            Self::TwentyFive => MilestoneReward {
                name: "Golden Bug Net",
                item: item_id(1991),
            },
            Self::Thirty => MilestoneReward {
                name: "Golden Fishing Rod",
                item: GOLDEN_FISHING_ROD,
            },
        }
    }
}

/// Reward granted at an Angler milestone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MilestoneReward {
    /// Display name.
    pub name: &'static str,
    /// Item granted.
    pub item: ItemId,
}

/// Repeatable Angler turn-in reward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepeatableReward {
    /// Display name.
    pub name: &'static str,
    /// Item granted.
    pub item: ItemId,
    /// Stack size granted.
    pub quantity: u16,
}

const REPEATABLE_REWARDS: [RepeatableReward; 5] = [
    RepeatableReward {
        name: "Fishing Potion",
        item: item_id(2351),
        quantity: 2,
    },
    RepeatableReward {
        name: "Crate Potion",
        item: item_id(2352),
        quantity: 2,
    },
    RepeatableReward {
        name: "Sonar Potion",
        item: item_id(2353),
        quantity: 2,
    },
    RepeatableReward {
        name: "Apprentice Bait",
        item: item_id(2670),
        quantity: 5,
    },
    RepeatableReward {
        name: "Master Bait",
        item: item_id(2672),
        quantity: 3,
    },
];

/// Reward from completing a daily Angler quest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnglerReward {
    /// Milestone reward, when the total count hits 5/10/15/20/25/30.
    pub milestone: Option<MilestoneReward>,
    /// Repeatable reward rolled for every turn-in.
    pub repeatable: RepeatableReward,
}

/// Errors from Angler quest turn-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnglerError {
    /// No daily quest has been rolled.
    NoActiveQuest,
    /// Today's quest was already handed in.
    AlreadyCompletedToday,
    /// The fish does not match the active quest.
    WrongFish {
        /// Expected quest fish.
        expected: ItemId,
        /// Offered fish.
        got: ItemId,
    },
    /// Conditions do not match the active quest.
    InvalidQuestLocation,
}

/// Angler daily quest progress and milestone tracking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnglerQuestState {
    /// Current in-game day.
    pub day: u32,
    /// Active daily quest, if rolled.
    pub current_quest: Option<AnglerQuest>,
    /// Whether today's quest was completed.
    pub completed_today: bool,
    /// Total completed Angler quests across all days.
    pub completed_total: u32,
}

impl Default for AnglerQuestState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnglerQuestState {
    /// Create fresh Angler progress starting on day 1.
    pub const fn new() -> Self {
        Self {
            day: 1,
            current_quest: None,
            completed_today: false,
            completed_total: 0,
        }
    }

    /// Roll the daily quest for `day`. Deterministic for a given RNG state and
    /// avoids repeating the immediately previous fish when possible.
    pub fn roll_daily_quest(&mut self, day: u32, rng: &mut FishingRng) -> AnglerQuest {
        self.day = day;
        self.completed_today = false;
        let mut idx = rng.choose_index(ANGLER_QUESTS.len());
        if let Some(previous) = self.current_quest {
            if ANGLER_QUESTS.len() > 1 && ANGLER_QUESTS[idx].fish_item == previous.fish_item {
                idx = (idx + 1) % ANGLER_QUESTS.len();
            }
        }
        let quest = ANGLER_QUESTS[idx];
        self.current_quest = Some(quest);
        quest
    }

    /// Active quest, if any.
    pub const fn current(&self) -> Option<AnglerQuest> {
        self.current_quest
    }

    /// Whether the 30-quest Golden Fishing Rod milestone has been reached.
    pub const fn golden_fishing_rod_unlocked(&self) -> bool {
        self.completed_total >= 30
    }

    /// Turn in `fish` for the active daily quest.
    pub fn turn_in(
        &mut self,
        fish: ItemId,
        rng: &mut FishingRng,
    ) -> Result<AnglerReward, AnglerError> {
        let Some(active) = self.current_quest else {
            return Err(AnglerError::NoActiveQuest);
        };
        if self.completed_today {
            return Err(AnglerError::AlreadyCompletedToday);
        }
        if fish != active.fish_item {
            return Err(AnglerError::WrongFish {
                expected: active.fish_item,
                got: fish,
            });
        }

        self.completed_today = true;
        self.completed_total += 1;
        let milestone = AnglerMilestone::from_count(self.completed_total).map(|m| m.reward());
        let repeatable = REPEATABLE_REWARDS[rng.choose_index(REPEATABLE_REWARDS.len())];
        Ok(AnglerReward {
            milestone,
            repeatable,
        })
    }

    /// Turn in `fish` and require that `cond` matches the quest's biome,
    /// layer, Hardmode and water requirements.
    pub fn turn_in_for_conditions(
        &mut self,
        fish: ItemId,
        cond: &FishingConditions,
        rng: &mut FishingRng,
    ) -> Result<AnglerReward, AnglerError> {
        if let Some(active) = self.current_quest {
            if !active.matches(cond) {
                return Err(AnglerError::InvalidQuestLocation);
            }
        }
        self.turn_in(fish, rng)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        let diff = if a > b { a - b } else { b - a };
        diff < 0.001
    }

    #[test]
    fn rng_is_deterministic() {
        let mut a = FishingRng::new(42);
        let mut b = FishingRng::new(42);
        for _ in 0..64 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut c = FishingRng::new(0);
        let mut d = FishingRng::new(0);
        assert_eq!(c.next_u64(), d.next_u64());
        assert_ne!(FishingRng::new(1).next_u64(), FishingRng::new(2).next_u64());
    }

    #[test]
    fn fishing_power_additive_modifiers() {
        let base = FishingConditions {
            rod_power: 30,
            bait_power: 10,
            ..FishingConditions::default()
        };
        assert!(approx(compute_fishing_power(&base), 40.0));

        let potion = FishingConditions {
            fishing_potion: true,
            ..base
        };
        assert!(approx(compute_fishing_power(&potion), 55.0));

        let extras = FishingConditions {
            tipsy: true,
            gummy_worm: true,
            chum_count: 3,
            ..base
        };
        assert!(approx(
            compute_fishing_power(&extras),
            40.0 + 5.0 + 3.0 + 20.0
        ));

        // Chum table: 0/11/17/20 and clamps above 3.
        assert_eq!(chum_bonus(0), 0);
        assert_eq!(chum_bonus(1), 11);
        assert_eq!(chum_bonus(2), 17);
        assert_eq!(chum_bonus(3), 20);
        assert_eq!(chum_bonus(4), 20);
        assert_eq!(chum_bonus(255), 20);

        let equipment = FishingConditions {
            equipment_bonus: 10,
            ..base
        };
        assert!(approx(compute_fishing_power(&equipment), 50.0));
    }

    #[test]
    fn fishing_power_time_weather_moon_modifiers() {
        let cond = FishingConditions {
            rod_power: 40,
            bait_power: 0,
            ..FishingConditions::default()
        };
        let base = 40.0;

        // Dawn 4:30-6:00 and dusk 18:00-19:30 give +30%.
        for &t in &[270_u16, 300, 359, 1080, 1100, 1169] {
            let c = FishingConditions {
                time_minutes: t,
                ..cond
            };
            assert!(approx(compute_fishing_power(&c), base * 1.3));
        }
        // 9:00-15:00 and 21:18-2:18 give -20%.
        for &t in &[540_u16, 700, 899, 1278, 0, 137, 1380] {
            let c = FishingConditions {
                time_minutes: t,
                ..cond
            };
            assert!(approx(compute_fishing_power(&c), base * 0.8));
        }
        // Neutral boundaries.
        for &t in &[0_u16, 138, 360, 539, 900, 1079, 1170, 1277] {
            let c = FishingConditions {
                time_minutes: t,
                ..cond
            };
            if t == 0 {
                continue; // 0 is within the night penalty (21:18-2:18)
            }
            assert!(approx(compute_fishing_power(&c), base));
        }
        let midnight = FishingConditions {
            time_minutes: 0,
            ..cond
        };
        assert!(approx(compute_fishing_power(&midnight), base * 0.8));
        let dawn_start = FishingConditions {
            time_minutes: 270,
            ..cond
        };
        assert!(approx(compute_fishing_power(&dawn_start), base * 1.3));

        let rain = FishingConditions {
            weather: Weather::Rain,
            ..cond
        };
        assert!(approx(compute_fishing_power(&rain), base * 1.2));
        let cloudy = FishingConditions {
            weather: Weather::Cloudy,
            ..cond
        };
        assert!(approx(compute_fishing_power(&cloudy), base * 1.1));

        let full = FishingConditions {
            moon_phase: MoonPhase::FullMoon,
            ..cond
        };
        assert!(approx(compute_fishing_power(&full), base * 1.1));
        let gibbous = FishingConditions {
            moon_phase: MoonPhase::Gibbous,
            ..cond
        };
        assert!(approx(compute_fishing_power(&gibbous), base * 1.05));
        let quarter = FishingConditions {
            moon_phase: MoonPhase::Quarter,
            ..cond
        };
        assert!(approx(compute_fishing_power(&quarter), base));
        let crescent = FishingConditions {
            moon_phase: MoonPhase::Crescent,
            ..cond
        };
        assert!(approx(compute_fishing_power(&crescent), base * 0.95));
        let new = FishingConditions {
            moon_phase: MoonPhase::NewMoon,
            ..cond
        };
        assert!(approx(compute_fishing_power(&new), base * 0.9));
    }

    #[test]
    fn pond_penalty_and_junk_threshold() {
        let cond = FishingConditions {
            rod_power: 40,
            pond_size: 150,
            ..FishingConditions::default()
        };
        assert!(approx(pond_size_factor(&cond), 0.75));
        assert!(approx(compute_fishing_power(&cond), 30.0));

        let full = FishingConditions {
            pond_size: 300,
            ..cond
        };
        assert!(approx(compute_fishing_power(&full), 40.0));

        // Ocean needs 1000 tiles.
        let ocean = FishingConditions {
            biome: FishingBiome::Ocean,
            pond_size: 500,
            ..cond
        };
        assert_eq!(required_pond_size(&ocean), 1000);
        assert!(approx(pond_size_factor(&ocean), 0.75));

        // Honey needs only 50 tiles.
        let honey = FishingConditions {
            liquid: LiquidKind::Honey,
            pond_size: 25,
            ..cond
        };
        assert_eq!(required_pond_size(&honey), 50);
        assert!(approx(pond_size_factor(&honey), 0.75));
        let honey_full = FishingConditions {
            liquid: LiquidKind::Honey,
            pond_size: 50,
            ..cond
        };
        assert!(approx(pond_size_factor(&honey_full), 1.0));

        // Junk is only allowed in water ponds smaller than 75 tiles.
        let tiny = FishingConditions {
            pond_size: 74,
            ..FishingConditions::default()
        };
        let threshold = FishingConditions {
            pond_size: 75,
            ..FishingConditions::default()
        };
        assert!(allows_junk(&tiny));
        assert!(!allows_junk(&threshold));
        let honey_tiny = FishingConditions {
            liquid: LiquidKind::Honey,
            pond_size: 10,
            ..FishingConditions::default()
        };
        assert!(!allows_junk(&honey_tiny));

        // Roll many catches: tiny pond eventually yields junk, full pond never.
        let mut rng = FishingRng::new(7);
        let mut saw_junk = false;
        for _ in 0..200 {
            if let CatchOutcome::Junk(_) = roll_catch(&tiny, &mut rng) {
                saw_junk = true;
                break;
            }
        }
        assert!(saw_junk);

        let full_water = FishingConditions {
            pond_size: 300,
            ..FishingConditions::default()
        };
        let mut rng = FishingRng::new(7);
        for _ in 0..500 {
            assert!(!matches!(
                roll_catch(&full_water, &mut rng),
                CatchOutcome::Junk(_)
            ));
        }
    }

    #[test]
    fn lava_fishing_gating() {
        let lava = FishingConditions {
            rod_power: 20,
            liquid: LiquidKind::Lava,
            pond_size: 300,
            biome: FishingBiome::Underworld,
            layer: FishingLayer::Underworld,
            ..FishingConditions::default()
        };
        assert!(!lava_fishing_allowed(&lava));
        assert_eq!(validate_lava(&lava), Err(FishingError::LavaRequiresGear));

        let mut session = FishingSession::new(lava, 11);
        assert_eq!(session.cast(), Err(FishingError::LavaRequiresGear));

        let with_rod = FishingConditions {
            has_lava_fishing_gear: true,
            ..lava
        };
        assert_eq!(validate_lava(&with_rod), Ok(()));
        let mut session = FishingSession::new(with_rod, 11);
        assert_eq!(session.cast(), Ok(()));

        let with_bait = FishingConditions {
            has_hell_bait: true,
            ..lava
        };
        assert_eq!(validate_lava(&with_bait), Ok(()));

        let water = FishingConditions::default();
        assert_eq!(validate_lava(&water), Ok(()));
    }

    #[test]
    fn truffle_worm_summons_duke_fishron() {
        assert_eq!(TRUFFLE_WORM.get(), 2673);
        assert_eq!(DUKE_FISHRON.get(), 370);

        let ocean = FishingConditions {
            biome: FishingBiome::Ocean,
            layer: FishingLayer::Surface,
            pond_size: 1000,
            ..FishingConditions::default()
        };
        let mut rng = FishingRng::new(1234);
        let mut summon = None;
        for _ in 0..1000 {
            if let CatchOutcome::BossSummon(npc) = roll_catch(&ocean, &mut rng) {
                summon = Some(npc);
                break;
            }
        }
        assert_eq!(summon, Some(DUKE_FISHRON));

        let forest = FishingConditions {
            biome: FishingBiome::Forest,
            pond_size: 300,
            ..FishingConditions::default()
        };
        let mut rng = FishingRng::new(1234);
        for _ in 0..500 {
            assert!(!matches!(
                roll_catch(&forest, &mut rng),
                CatchOutcome::BossSummon(_)
            ));
        }
    }

    #[test]
    fn blood_moon_enemy_and_crate_rolls() {
        let blood = FishingConditions {
            blood_moon: true,
            pond_size: 300,
            ..FishingConditions::default()
        };
        let mut rng = FishingRng::new(99);
        let mut found = false;
        for _ in 0..500 {
            if matches!(
                roll_catch(&blood, &mut rng),
                CatchOutcome::BloodMoonEnemy(_)
            ) {
                found = true;
                break;
            }
        }
        assert!(found);

        let crate_cond = FishingConditions {
            crate_potion: true,
            ..FishingConditions::default()
        };
        assert!(approx(crate_chance(&crate_cond), 0.10));
        assert!(approx(crate_chance(&FishingConditions::default()), 0.05));
        let mut rng = FishingRng::new(5);
        let mut got_crate = false;
        for _ in 0..500 {
            if matches!(roll_catch(&crate_cond, &mut rng), CatchOutcome::Crate(_)) {
                got_crate = true;
                break;
            }
        }
        assert!(got_crate);
    }

    #[test]
    fn bobber_lifecycle_and_sonar() {
        let cond = FishingConditions {
            rod_power: 50,
            bait_power: 10,
            sonar_potion: true,
            ..FishingConditions::default()
        };
        let mut session = FishingSession::new(cond, 2024);
        assert_eq!(session.state(), BobberState::Idle);
        assert_eq!(session.reel_in(), Err(FishingError::NotBiting));

        assert_eq!(session.cast(), Ok(()));
        assert!(matches!(
            session.state(),
            BobberState::Casting {
                remaining_ticks: CAST_TICKS
            }
        ));
        assert_eq!(session.cast(), Err(FishingError::NotIdle));

        assert!(session.step_until_biting(5000).is_some());
        assert!(matches!(session.state(), BobberState::Biting { .. }));

        let preview = session.sonar_preview();
        assert!(preview.is_some());
        let result = session.reel_in().expect("should reel in");
        assert_eq!(preview, Some(result.outcome));
        assert!(matches!(session.state(), BobberState::Reeling));

        let mut returned = false;
        for _ in 0..REEL_TICKS {
            if session.step() == Some(FishingEvent::ReturnedToIdle) {
                returned = true;
                break;
            }
        }
        assert!(returned);
        assert_eq!(session.state(), BobberState::Idle);
        assert_eq!(session.sonar_preview(), None);
    }

    #[test]
    fn bobber_missed_bite_returns_to_idle() {
        let cond = FishingConditions {
            rod_power: 50,
            ..FishingConditions::default()
        };
        let mut session = FishingSession::new(cond, 77);
        session.cast().unwrap();
        let mut events = 0_u32;
        let mut missed = false;
        for _ in 0..5000 {
            match session.step() {
                Some(FishingEvent::Waiting) => events += 1,
                Some(FishingEvent::Biting) => events += 1,
                Some(FishingEvent::Missed) => {
                    missed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(missed);
        assert_eq!(events, 2);
        assert_eq!(session.state(), BobberState::Idle);
        assert_eq!(session.reel_in(), Err(FishingError::NotBiting));
    }

    #[test]
    fn bait_consumption_chance_and_tackle_box() {
        assert!(approx(bait_consumption_chance(0, false), 1.0));
        assert!(approx(bait_consumption_chance(0, true), 0.75));
        assert!(approx(bait_consumption_chance(6, false), 0.5));
        assert!(approx(bait_consumption_chance(6, true), 0.375));
        assert!(approx(bait_consumption_chance(18, false), 0.25));
        assert!(approx(bait_consumption_chance(18, true), 0.1875));

        // Bait power 0 always consumes bait.
        let cond = FishingConditions {
            rod_power: 30,
            bait_power: 0,
            ..FishingConditions::default()
        };
        let mut session = FishingSession::new(cond, 3);
        for _ in 0..5 {
            session.cast().unwrap();
            assert!(session.step_until_biting(5000).is_some());
            let result = session.reel_in().unwrap();
            assert!(result.bait_consumed);
            while session.state() != BobberState::Idle {
                session.step();
            }
        }

        // With high bait power and a Tackle Box, some bait survives.
        let high_bait = FishingConditions {
            rod_power: 30,
            bait_power: 24,
            ..FishingConditions::default()
        };
        let mut session = FishingSession::with_tackle_box(high_bait, true, 55);
        let mut consumed = 0_u32;
        for _ in 0..120 {
            session.cast().unwrap();
            assert!(session.step_until_biting(20_000).is_some());
            let result = session.reel_in().unwrap();
            if result.bait_consumed {
                consumed += 1;
            }
            while session.state() != BobberState::Idle {
                session.step();
            }
        }
        assert!(consumed > 0);
        assert!(consumed < 120);
    }

    #[test]
    fn session_determinism() {
        let cond = FishingConditions {
            rod_power: 45,
            bait_power: 15,
            sonar_potion: true,
            pond_size: 300,
            ..FishingConditions::default()
        };
        let mut a = FishingSession::new(cond, 9090);
        let mut b = FishingSession::new(cond, 9090);
        for _ in 0..10 {
            a.cast().unwrap();
            b.cast().unwrap();
            loop {
                let sa = a.step();
                let sb = b.step();
                assert_eq!(sa, sb);
                if matches!(a.state(), BobberState::Biting { .. }) {
                    break;
                }
            }
            assert_eq!(a.sonar_preview(), b.sonar_preview());
            let ra = a.reel_in().unwrap();
            let rb = b.reel_in().unwrap();
            assert_eq!(ra, rb);
            while a.state() != BobberState::Idle {
                assert_eq!(a.step(), b.step());
            }
        }
    }

    #[test]
    fn angler_quest_matching_and_validation() {
        let amanita = ANGLER_QUESTS[0];
        assert_eq!(amanita.name, "Amanita Fungifin");
        let matching = FishingConditions {
            biome: FishingBiome::Mushroom,
            layer: FishingLayer::Surface,
            liquid: LiquidKind::Water,
            pond_size: 300,
            ..FishingConditions::default()
        };
        assert!(amanita.matches(&matching));
        let wrong_biome = FishingConditions {
            biome: FishingBiome::Forest,
            ..matching
        };
        assert!(!amanita.matches(&wrong_biome));
        let wrong_layer = FishingConditions {
            layer: FishingLayer::Cavern,
            ..matching
        };
        assert!(!amanita.matches(&wrong_layer));

        // Hardmode-gated quest rejects non-hardmode conditions.
        let ichorfish = ANGLER_QUESTS
            .iter()
            .find(|q| q.name == "Ichorfish")
            .copied()
            .unwrap();
        let crimson = FishingConditions {
            biome: FishingBiome::Crimson,
            layer: FishingLayer::Surface,
            liquid: LiquidKind::Water,
            hardmode: false,
            ..FishingConditions::default()
        };
        assert!(!ichorfish.matches(&crimson));
        let crimson_hm = FishingConditions {
            hardmode: true,
            ..crimson
        };
        assert!(ichorfish.matches(&crimson_hm));

        // Daily selection is deterministic and quest fish can be hooked.
        let mut rng_a = FishingRng::new(31415);
        let mut rng_b = FishingRng::new(31415);
        let mut state_a = AnglerQuestState::new();
        let mut state_b = AnglerQuestState::new();
        let quest_a = state_a.roll_daily_quest(1, &mut rng_a);
        let quest_b = state_b.roll_daily_quest(1, &mut rng_b);
        assert_eq!(quest_a, quest_b);

        let mut turn_rng = FishingRng::new(2718);
        assert_eq!(
            state_a.turn_in(item_id(2300), &mut turn_rng),
            Err(AnglerError::WrongFish {
                expected: quest_a.fish_item,
                got: item_id(2300),
            })
        );

        let reward = state_a.turn_in(quest_a.fish_item, &mut turn_rng).unwrap();
        assert!(reward.milestone.is_none());
        assert_eq!(
            state_a.turn_in(quest_a.fish_item, &mut turn_rng),
            Err(AnglerError::AlreadyCompletedToday)
        );

        // Location validation.
        let mut fresh = AnglerQuestState::new();
        let mut rng = FishingRng::new(1);
        let q = fresh.roll_daily_quest(2, &mut rng);
        let wrong = FishingConditions {
            biome: if q.biome == FishingBiome::Forest {
                FishingBiome::Ocean
            } else {
                FishingBiome::Forest
            },
            ..FishingConditions::default()
        };
        assert_eq!(
            fresh.turn_in_for_conditions(q.fish_item, &wrong, &mut rng),
            Err(AnglerError::InvalidQuestLocation)
        );
    }

    #[test]
    fn angler_quest_fish_catch_and_milestones() {
        // A matching active quest can yield a QuestFish outcome.
        let quest = ANGLER_QUESTS[0];
        let cond = FishingConditions {
            biome: quest.biome,
            layer: quest.layer.unwrap_or(FishingLayer::Surface),
            liquid: LiquidKind::Water,
            pond_size: 300,
            ..FishingConditions::default()
        };
        let mut rng = FishingRng::new(8080);
        let mut got_quest_fish = false;
        for _ in 0..500 {
            if matches!(
                roll_catch_with_quest(&cond, Some(&quest), &mut rng),
                CatchOutcome::QuestFish(_)
            ) {
                got_quest_fish = true;
                break;
            }
        }
        assert!(got_quest_fish);

        // Complete 30 daily quests and verify every milestone and Golden Rod.
        let mut state = AnglerQuestState::new();
        let mut rng = FishingRng::new(2025);
        let expected_counts = [5_u32, 10, 15, 20, 25, 30];
        let mut milestone_counts = [0_u32; 6];
        for day in 1..=30 {
            let quest = state.roll_daily_quest(day, &mut rng);
            let reward = state.turn_in(quest.fish_item, &mut rng).unwrap();
            assert!(!reward.repeatable.name.is_empty());
            assert!(reward.repeatable.quantity > 0);
            if let Some(milestone) = reward.milestone {
                let idx = expected_counts
                    .iter()
                    .position(|&c| c == day)
                    .expect("milestone on expected day");
                assert_eq!(
                    milestone.item,
                    AnglerMilestone::from_count(day).unwrap().reward().item
                );
                milestone_counts[idx] += 1;
                if day == 30 {
                    assert_eq!(milestone.name, "Golden Fishing Rod");
                    assert_eq!(milestone.item, GOLDEN_FISHING_ROD);
                    assert_eq!(milestone.item.get(), 3487);
                }
            } else {
                assert!(!expected_counts.contains(&day));
            }
            assert_eq!(state.completed_total, day);
            assert_eq!(state.golden_fishing_rod_unlocked(), day >= 30);
        }
        assert_eq!(milestone_counts, [1, 1, 1, 1, 1, 1]);

        // A 31st quest has no milestone but still gives a repeatable reward.
        let quest = state.roll_daily_quest(31, &mut rng);
        let reward = state.turn_in(quest.fish_item, &mut rng).unwrap();
        assert!(reward.milestone.is_none());
        assert_eq!(state.completed_total, 31);

        // No active quest error.
        let mut empty = AnglerQuestState::new();
        let mut rng = FishingRng::new(1);
        assert_eq!(
            empty.turn_in(GOLDEN_FISHING_ROD, &mut rng),
            Err(AnglerError::NoActiveQuest)
        );
    }
}
