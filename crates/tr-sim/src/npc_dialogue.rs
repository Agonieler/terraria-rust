//! Vanilla town NPC dialogue, modifier prefixes, Goblin reforging, Nurse
//! healing, Guide crafting help, and dynamic shops.

use alloc::vec::Vec;
use tr_core::{ItemId, NpcId, PrefixId};

use crate::recipes::RecipeRegistry;
use crate::town::{ShopEntry, ShopInventory, TownBiome};

// Canonical vanilla NPC IDs.
const NPC_MERCHANT: u16 = 17;
const NPC_NURSE: u16 = 18;
const NPC_ARMS_DEALER: u16 = 19;
const NPC_DRYAD: u16 = 20;
const NPC_GUIDE: u16 = 22;
const NPC_DEMOLITIONIST: u16 = 38;
const NPC_CLOTHIER: u16 = 54;
const NPC_GOBLIN_TINKERER: u16 = 107;
const NPC_WIZARD: u16 = 108;
const NPC_MECHANIC: u16 = 124;
const NPC_TRUFFLE: u16 = 160;
const NPC_STEAMPUNKER: u16 = 178;
const NPC_CYBORG: u16 = 209;
const NPC_WITCH_DOCTOR: u16 = 228;
const NPC_ANGLER: u16 = 369;

// Canonical vanilla item IDs used by the town shops.
const ITEM_TORCH: u16 = 8;
const ITEM_ACORN: u16 = 27;
const ITEM_LESSER_HEALING_POTION: u16 = 28;
const ITEM_IRON_ANVIL: u16 = 35;
const ITEM_SUNFLOWER: u16 = 63;
const ITEM_PURIFICATION_POWDER: u16 = 66;
const ITEM_PIGGY_BANK: u16 = 87;
const ITEM_MINING_HELMET: u16 = 88;
const ITEM_FLINTLOCK_PISTOL: u16 = 95;
const ITEM_MUSKET_BALL: u16 = 97;
const ITEM_MINISHARK: u16 = 98;
const ITEM_ROCKET_BOOTS: u16 = 128;
const ITEM_BOMB: u16 = 166;
const ITEM_DYNAMITE: u16 = 167;
const ITEM_GRENADE: u16 = 168;
const ITEM_RULER: u16 = 486;
const ITEM_CRYSTAL_BALL: u16 = 487;
const ITEM_WRENCH: u16 = 509;
const ITEM_WIRE_CUTTER: u16 = 510;
const ITEM_WIRE: u16 = 530;
const ITEM_SPELL_TOME: u16 = 531;
const ITEM_CLENTAMINATOR: u16 = 779;
const ITEM_GREEN_SOLUTION: u16 = 780;
const ITEM_ROCKET_I: u16 = 771;
const ITEM_ROPE: u16 = 965;
const ITEM_LEAF_WINGS: u16 = 1165;
const ITEM_IMBUING_STATION: u16 = 1430;
const ITEM_TELEPORTER: u16 = 1430;
const ITEM_AUTOHAMMER: u16 = 1551;
const ITEM_BUG_NET: u16 = 1991;
const ITEM_MECHANICS_ROD: u16 = 2289;
const ITEM_TINKERERS_WORKSHOP: u16 = 398;

// Vanilla 1.4.6.2 pylon item IDs.
const ITEM_OCEAN_PYLON: u16 = 4874;
const ITEM_FOREST_PYLON: u16 = 4875;
const ITEM_DESERT_PYLON: u16 = 4876;
const ITEM_JUNGLE_PYLON: u16 = 4877;
const ITEM_SNOW_PYLON: u16 = 4878;
const ITEM_CAVERN_PYLON: u16 = 4879;
const ITEM_HALLOW_PYLON: u16 = 4880;
const ITEM_MUSHROOM_PYLON: u16 = 4923;

// Canonical vanilla prefix IDs.
const PREFIX_LIGHT: u8 = 15;
const PREFIX_RAPID: u8 = 17;
const PREFIX_KEEN: u8 = 26;
const PREFIX_SHODDY: u8 = 31;
const PREFIX_SLUGGISH: u8 = 33;
const PREFIX_ANNOYING: u8 = 34;
const PREFIX_BROKEN: u8 = 39;
const PREFIX_DEADLY: u8 = 43;
const PREFIX_CELESTIAL: u8 = 51;
const PREFIX_MASTERFUL: u8 = 52;
const PREFIX_FORCEFUL: u8 = 53;
const PREFIX_SUPERIOR: u8 = 55;
const PREFIX_RUTHLESS: u8 = 57;
const PREFIX_STRONG: u8 = 58;
const PREFIX_GODLY: u8 = 59;
const PREFIX_DEMONIC: u8 = 60;
const PREFIX_GUARDING: u8 = 63;
const PREFIX_ARMORED: u8 = 64;
const PREFIX_WARDING: u8 = 65;
const PREFIX_ARCANE: u8 = 66;
const PREFIX_LUCKY: u8 = 68;
const PREFIX_MENACING: u8 = 72;
const PREFIX_QUICK: u8 = 76;
const PREFIX_VIOLENT: u8 = 80;
const PREFIX_LEGENDARY: u8 = 81;
const PREFIX_UNREAL: u8 = 82;
const PREFIX_MYTHICAL: u8 = 83;

const ALL_PREFIX_IDS: [u8; 27] = [
    PREFIX_LIGHT,
    PREFIX_RAPID,
    PREFIX_KEEN,
    PREFIX_SHODDY,
    PREFIX_SLUGGISH,
    PREFIX_ANNOYING,
    PREFIX_BROKEN,
    PREFIX_DEADLY,
    PREFIX_CELESTIAL,
    PREFIX_MASTERFUL,
    PREFIX_FORCEFUL,
    PREFIX_SUPERIOR,
    PREFIX_RUTHLESS,
    PREFIX_STRONG,
    PREFIX_GODLY,
    PREFIX_DEMONIC,
    PREFIX_GUARDING,
    PREFIX_ARMORED,
    PREFIX_WARDING,
    PREFIX_ARCANE,
    PREFIX_LUCKY,
    PREFIX_MENACING,
    PREFIX_QUICK,
    PREFIX_VIOLENT,
    PREFIX_LEGENDARY,
    PREFIX_UNREAL,
    PREFIX_MYTHICAL,
];

/// Which item pool a modifier prefix belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrefixCategory {
    /// Weapon modifier shared by all weapon classes.
    Universal,
    /// Melee-only modifier.
    Melee,
    /// Ranged-only modifier.
    Ranged,
    /// Magic-only modifier.
    Magic,
    /// Accessory modifier.
    Accessory,
    /// Low-tier or negative modifier shared by weapon classes.
    Common,
}

/// Normalized stat changes and value multiplier for one prefix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrefixStats {
    /// Prefix identifier.
    pub id: PrefixId,
    /// Vanilla English modifier name.
    pub name: &'static str,
    /// Roll category.
    pub category: PrefixCategory,
    /// Damage multiplier (`1.0` means unchanged).
    pub damage_mult: f32,
    /// Use-speed multiplier (`1.0` means unchanged).
    pub speed_mult: f32,
    /// Critical strike chance added in percentage points.
    pub crit_bonus: i16,
    /// Knockback multiplier.
    pub knockback_mult: f32,
    /// Melee scale multiplier.
    pub size_mult: f32,
    /// Projectile velocity multiplier.
    pub velocity_mult: f32,
    /// Mana cost multiplier.
    pub mana_cost_mult: f32,
    /// Flat defense added (accessories).
    pub defense_bonus: i16,
    /// Movement speed multiplier (accessories).
    pub move_speed_mult: f32,
    /// Melee speed multiplier (accessories).
    pub melee_speed_mult: f32,
    /// Flat mana added (accessories).
    pub mana_bonus: i16,
    /// Sale and reforge value multiplier.
    pub value_mult: f32,
}

impl PrefixStats {
    const BASE: Self = Self {
        id: PrefixId::MIN,
        name: "",
        category: PrefixCategory::Universal,
        damage_mult: 1.0,
        speed_mult: 1.0,
        crit_bonus: 0,
        knockback_mult: 1.0,
        size_mult: 1.0,
        velocity_mult: 1.0,
        mana_cost_mult: 1.0,
        defense_bonus: 0,
        move_speed_mult: 1.0,
        melee_speed_mult: 1.0,
        mana_bonus: 0,
        value_mult: 1.0,
    };
}

/// Look up the vanilla modifier data for `prefix`.
///
/// Unknown or unused IDs, including `0` (`None`), return `None`.
pub fn prefix_stats(prefix: PrefixId) -> Option<PrefixStats> {
    use PrefixCategory::{Accessory, Common, Magic, Melee, Ranged, Universal};
    let stats = match prefix.get() {
        PREFIX_LEGENDARY => PrefixStats {
            id: prefix,
            name: "Legendary",
            category: Melee,
            damage_mult: 1.15,
            speed_mult: 1.10,
            crit_bonus: 5,
            knockback_mult: 1.15,
            size_mult: 1.10,
            value_mult: 2.10,
            ..PrefixStats::BASE
        },
        PREFIX_UNREAL => PrefixStats {
            id: prefix,
            name: "Unreal",
            category: Ranged,
            damage_mult: 1.15,
            speed_mult: 1.10,
            crit_bonus: 5,
            knockback_mult: 1.15,
            velocity_mult: 1.10,
            value_mult: 2.10,
            ..PrefixStats::BASE
        },
        PREFIX_MYTHICAL => PrefixStats {
            id: prefix,
            name: "Mythical",
            category: Magic,
            damage_mult: 1.15,
            speed_mult: 1.10,
            crit_bonus: 5,
            knockback_mult: 1.15,
            mana_cost_mult: 0.90,
            value_mult: 2.10,
            ..PrefixStats::BASE
        },
        PREFIX_GODLY => PrefixStats {
            id: prefix,
            name: "Godly",
            category: Melee,
            damage_mult: 1.15,
            crit_bonus: 5,
            knockback_mult: 1.10,
            value_mult: 1.50,
            ..PrefixStats::BASE
        },
        PREFIX_DEMONIC => PrefixStats {
            id: prefix,
            name: "Demonic",
            category: Melee,
            damage_mult: 1.15,
            crit_bonus: 5,
            knockback_mult: 1.10,
            value_mult: 1.50,
            ..PrefixStats::BASE
        },
        PREFIX_LIGHT => PrefixStats {
            id: prefix,
            name: "Light",
            category: Melee,
            speed_mult: 1.15,
            knockback_mult: 0.90,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_BROKEN => PrefixStats {
            id: prefix,
            name: "Broken",
            category: Melee,
            damage_mult: 0.70,
            knockback_mult: 0.80,
            value_mult: 0.45,
            ..PrefixStats::BASE
        },
        PREFIX_RAPID => PrefixStats {
            id: prefix,
            name: "Rapid",
            category: Ranged,
            speed_mult: 1.15,
            knockback_mult: 0.90,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_DEADLY => PrefixStats {
            id: prefix,
            name: "Deadly",
            category: Ranged,
            damage_mult: 1.10,
            crit_bonus: 5,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_MASTERFUL => PrefixStats {
            id: prefix,
            name: "Masterful",
            category: Magic,
            damage_mult: 1.15,
            knockback_mult: 1.10,
            mana_cost_mult: 0.90,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_CELESTIAL => PrefixStats {
            id: prefix,
            name: "Celestial",
            category: Magic,
            damage_mult: 1.10,
            speed_mult: 1.10,
            mana_cost_mult: 0.90,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_WARDING => PrefixStats {
            id: prefix,
            name: "Warding",
            category: Accessory,
            defense_bonus: 4,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_MENACING => PrefixStats {
            id: prefix,
            name: "Menacing",
            category: Accessory,
            damage_mult: 1.04,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_LUCKY => PrefixStats {
            id: prefix,
            name: "Lucky",
            category: Accessory,
            crit_bonus: 4,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_QUICK => PrefixStats {
            id: prefix,
            name: "Quick",
            category: Accessory,
            move_speed_mult: 1.04,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_VIOLENT => PrefixStats {
            id: prefix,
            name: "Violent",
            category: Accessory,
            melee_speed_mult: 1.04,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_ARMORED => PrefixStats {
            id: prefix,
            name: "Armored",
            category: Accessory,
            defense_bonus: 3,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_GUARDING => PrefixStats {
            id: prefix,
            name: "Guarding",
            category: Accessory,
            defense_bonus: 2,
            value_mult: 1.10,
            ..PrefixStats::BASE
        },
        PREFIX_ARCANE => PrefixStats {
            id: prefix,
            name: "Arcane",
            category: Accessory,
            mana_bonus: 20,
            value_mult: 1.20,
            ..PrefixStats::BASE
        },
        PREFIX_KEEN => PrefixStats {
            id: prefix,
            name: "Keen",
            category: Universal,
            crit_bonus: 3,
            value_mult: 1.05,
            ..PrefixStats::BASE
        },
        PREFIX_SUPERIOR => PrefixStats {
            id: prefix,
            name: "Superior",
            category: Universal,
            damage_mult: 1.10,
            crit_bonus: 3,
            knockback_mult: 1.10,
            value_mult: 1.10,
            ..PrefixStats::BASE
        },
        PREFIX_FORCEFUL => PrefixStats {
            id: prefix,
            name: "Forceful",
            category: Universal,
            knockback_mult: 1.15,
            value_mult: 1.05,
            ..PrefixStats::BASE
        },
        PREFIX_STRONG => PrefixStats {
            id: prefix,
            name: "Strong",
            category: Universal,
            knockback_mult: 1.15,
            value_mult: 1.10,
            ..PrefixStats::BASE
        },
        PREFIX_RUTHLESS => PrefixStats {
            id: prefix,
            name: "Ruthless",
            category: Universal,
            damage_mult: 1.18,
            knockback_mult: 0.90,
            value_mult: 1.15,
            ..PrefixStats::BASE
        },
        PREFIX_SHODDY => PrefixStats {
            id: prefix,
            name: "Shoddy",
            category: Common,
            damage_mult: 0.90,
            knockback_mult: 0.85,
            value_mult: 0.75,
            ..PrefixStats::BASE
        },
        PREFIX_SLUGGISH => PrefixStats {
            id: prefix,
            name: "Sluggish",
            category: Common,
            speed_mult: 0.85,
            value_mult: 0.75,
            ..PrefixStats::BASE
        },
        PREFIX_ANNOYING => PrefixStats {
            id: prefix,
            name: "Annoying",
            category: Common,
            damage_mult: 0.85,
            knockback_mult: 0.85,
            value_mult: 0.75,
            ..PrefixStats::BASE
        },
        _ => return None,
    };
    Some(stats)
}

/// All vanity prefixes that can roll for `category`, in ascending ID order.
pub fn prefixes_for_category(category: PrefixCategory) -> Vec<PrefixId> {
    let mut pool = Vec::new();
    for raw in ALL_PREFIX_IDS {
        let Ok(id) = PrefixId::new(raw) else {
            continue;
        };
        let Some(stats) = prefix_stats(id) else {
            continue;
        };
        if category_allows(category, stats.category) {
            pool.push(id);
        }
    }
    pool
}

fn category_allows(roll: PrefixCategory, prefix: PrefixCategory) -> bool {
    match roll {
        PrefixCategory::Accessory => prefix == PrefixCategory::Accessory,
        PrefixCategory::Melee => matches!(
            prefix,
            PrefixCategory::Melee | PrefixCategory::Universal | PrefixCategory::Common
        ),
        PrefixCategory::Ranged => matches!(
            prefix,
            PrefixCategory::Ranged | PrefixCategory::Universal | PrefixCategory::Common
        ),
        PrefixCategory::Magic => matches!(
            prefix,
            PrefixCategory::Magic | PrefixCategory::Universal | PrefixCategory::Common
        ),
        PrefixCategory::Universal | PrefixCategory::Common => {
            matches!(prefix, PrefixCategory::Universal | PrefixCategory::Common)
        }
    }
}

/// Deterministic SplitMix64 generator used for reforging rolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReforgeRng {
    state: u64,
}

impl ReforgeRng {
    /// Create a generator from `seed`.
    pub const fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    /// Next 64-bit pseudo-random value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-ish value in `0..bound`; returns `0` when `bound == 0`.
    pub fn next_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }
}

/// Roll one valid prefix from `category`, avoiding `current_prefix` when an
/// alternative exists.
pub fn roll_reforge(
    category: PrefixCategory,
    current_prefix: impl Into<Option<PrefixId>>,
    rng: &mut ReforgeRng,
) -> PrefixId {
    let current = current_prefix.into();
    let pool = prefixes_for_category(category);
    let mut candidates = Vec::new();
    for id in pool {
        if Some(id) != current {
            candidates.push(id);
        }
    }
    if candidates.is_empty() {
        if let Some(id) = current.and_then(|id| {
            prefix_stats(id).map(|stats| {
                if category_allows(category, stats.category) {
                    id
                } else {
                    PrefixId::MIN
                }
            })
        }) {
            return id;
        }
        return PrefixId::MIN;
    }
    candidates[rng.next_below(candidates.len())]
}

fn sanitize_price_mult(mult: f32) -> f32 {
    if mult.is_finite() {
        mult.clamp(0.75, 1.50)
    } else {
        1.0
    }
}

fn round_to_u32(value: f32) -> u32 {
    if value.is_finite() && value > 0.0 {
        let rounded = value + 0.5;
        if rounded >= u32::MAX as f32 {
            u32::MAX
        } else {
            rounded as u32
        }
    } else {
        0
    }
}

/// Copper cost to reforge an item through the Goblin Tinkerer.
///
/// The current prefix's value multiplier is applied to `base_value`, then one
/// third is charged and the result is scaled by the happiness price multiplier.
pub fn reforge_cost_copper(
    base_value: u32,
    current_prefix: impl Into<Option<PrefixId>>,
    happiness_price_mult: f32,
) -> u32 {
    let value_mult = current_prefix
        .into()
        .and_then(prefix_stats)
        .map_or(1.0, |stats| stats.value_mult);
    let effective_value = base_value as f32 * value_mult;
    round_to_u32(effective_value / 3.0 * sanitize_price_mult(happiness_price_mult))
}

/// World progression stage used by the Nurse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgressionTier {
    /// Before the Wall of Flesh.
    PreHardmode,
    /// Hardmode before Plantera.
    Hardmode,
    /// After Plantera.
    PostPlantera,
    /// After Golem.
    PostGolem,
}

impl ProgressionTier {
    /// Base healing multiplier in basis points (`100` = ×1.00).
    pub const fn multiplier_bp(self) -> u16 {
        match self {
            Self::PreHardmode => 100,
            Self::Hardmode => 150,
            Self::PostPlantera => 200,
            Self::PostGolem => 300,
        }
    }

    /// Base healing multiplier as a float.
    pub fn multiplier(self) -> f32 {
        self.multiplier_bp() as f32 / 100.0
    }

    /// Derive the tier from world flags.
    pub const fn from_progress(
        hardmode: bool,
        plantera_defeated: bool,
        golem_defeated: bool,
    ) -> Self {
        if !hardmode {
            Self::PreHardmode
        } else if golem_defeated {
            Self::PostGolem
        } else if plantera_defeated {
            Self::PostPlantera
        } else {
            Self::Hardmode
        }
    }
}

/// Result of asking the Nurse for healing and debuff removal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NurseHealQuote {
    /// Missing health being restored.
    pub missing_hp: u32,
    /// Active debuffs that would be cleansed.
    pub active_debuffs: u8,
    /// Progression tier used for pricing.
    pub tier: ProgressionTier,
    /// Quoted cost before happiness scaling.
    pub base_cost_copper: u32,
    /// Final quoted copper cost.
    pub cost_copper: u32,
    /// Clamped happiness multiplier used.
    pub happiness_price_mult: f32,
}

/// Quote the Nurse's healing and debuff-cleansing service.
///
/// Missing health is charged at 75% copper per HP scaled by progression tier,
/// plus 750 copper per active debuff; the total is scaled by happiness.
pub fn quote_nurse_heal(
    missing_hp: u32,
    active_debuffs: u8,
    tier: ProgressionTier,
    happiness_price_mult: f32,
) -> NurseHealQuote {
    let mult = sanitize_price_mult(happiness_price_mult);
    let base = missing_hp as f32 * 0.75 * tier.multiplier() + active_debuffs as f32 * 750.0;
    let base_cost_copper = round_to_u32(base);
    let cost_copper = round_to_u32(base * mult);
    NurseHealQuote {
        missing_hp,
        active_debuffs,
        tier,
        base_cost_copper,
        cost_copper,
        happiness_price_mult: mult,
    }
}

/// Indices of recipes that consume `material`, directly or through a recipe
/// group containing it.
pub fn guide_recipes_using(recipes: &RecipeRegistry, material: ItemId) -> Vec<usize> {
    let groups = recipes.groups();
    recipes
        .recipes()
        .iter()
        .enumerate()
        .filter_map(|(index, recipe)| {
            let uses = recipe.ingredients.iter().any(|ingredient| {
                ingredient.item_id == material
                    || groups
                        .iter()
                        .any(|group| group.matches(material) && group.matches(ingredient.item_id))
            });
            if uses { Some(index) } else { None }
        })
        .collect()
}

/// World state used to assemble a town NPC's dynamic shop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShopWorldContext {
    /// Biome where the NPC is housed.
    pub biome: TownBiome,
    /// Whether it is currently day.
    pub is_day: bool,
    /// Whether a Blood Moon is active.
    pub is_blood_moon: bool,
    /// Whether the world is in Hardmode.
    pub hardmode: bool,
    /// Whether Plantera has been defeated.
    pub plantera_defeated: bool,
    /// Whether Golem has been defeated.
    pub golem_defeated: bool,
    /// NPC happiness price multiplier (clamped when applied).
    pub happiness_price_mult: f32,
}

impl Default for ShopWorldContext {
    fn default() -> Self {
        Self {
            biome: TownBiome::Forest,
            is_day: true,
            is_blood_moon: false,
            hardmode: false,
            plantera_defeated: false,
            golem_defeated: false,
            happiness_price_mult: 1.0,
        }
    }
}

impl ShopWorldContext {
    /// Build a minimal context with the most common flags.
    pub fn new(biome: TownBiome, is_day: bool, hardmode: bool, happiness_price_mult: f32) -> Self {
        Self {
            biome,
            is_day,
            hardmode,
            happiness_price_mult,
            ..Self::default()
        }
    }

    /// Set whether a Blood Moon is active.
    #[must_use]
    pub const fn with_blood_moon(mut self, active: bool) -> Self {
        self.is_blood_moon = active;
        self
    }

    /// Set post-Plantera progress.
    #[must_use]
    pub const fn with_plantera_defeated(mut self, defeated: bool) -> Self {
        self.plantera_defeated = defeated;
        self
    }

    /// Set post-Golem progress.
    #[must_use]
    pub const fn with_golem_defeated(mut self, defeated: bool) -> Self {
        self.golem_defeated = defeated;
        self
    }
}

fn item(raw: u16) -> ItemId {
    ItemId::new(raw).unwrap_or(ItemId::MIN)
}

fn pylon_for_biome(biome: TownBiome) -> ItemId {
    let raw = match biome {
        TownBiome::Forest => ITEM_FOREST_PYLON,
        TownBiome::Snow => ITEM_SNOW_PYLON,
        TownBiome::Desert => ITEM_DESERT_PYLON,
        TownBiome::Jungle => ITEM_JUNGLE_PYLON,
        TownBiome::Ocean => ITEM_OCEAN_PYLON,
        TownBiome::Underground => ITEM_CAVERN_PYLON,
        TownBiome::Hallow => ITEM_HALLOW_PYLON,
        TownBiome::Mushroom => ITEM_MUSHROOM_PYLON,
    };
    item(raw)
}

fn push_entry(entries: &mut Vec<ShopEntry>, raw: u16, base_price: u32, mult: f32) {
    let price = round_to_u32(base_price as f32 * mult);
    entries.push(ShopEntry::new(item(raw), price));
}

/// Build the dynamic stock for a town NPC in the given world context.
///
/// Listed prices already include the context happiness multiplier. A biome
/// pylon is appended when the multiplier is at most `0.90`.
pub fn build_npc_shop(npc: NpcId, ctx: &ShopWorldContext) -> ShopInventory {
    let mult = sanitize_price_mult(ctx.happiness_price_mult);
    let mut entries = Vec::new();
    let mut supported = true;

    match npc.get() {
        NPC_MERCHANT => {
            push_entry(&mut entries, ITEM_TORCH, 50, mult);
            push_entry(&mut entries, ITEM_ROPE, 10, mult);
            push_entry(&mut entries, ITEM_PIGGY_BANK, 10_000, mult);
            push_entry(&mut entries, ITEM_IRON_ANVIL, 500, mult);
            push_entry(&mut entries, ITEM_BUG_NET, 2_500, mult);
            push_entry(&mut entries, ITEM_LESSER_HEALING_POTION, 300, mult);
            if !ctx.is_day {
                push_entry(&mut entries, ITEM_MINING_HELMET, 40_000, mult);
            }
        }
        NPC_ARMS_DEALER => {
            push_entry(&mut entries, ITEM_FLINTLOCK_PISTOL, 50_000, mult);
            push_entry(&mut entries, ITEM_MUSKET_BALL, 8, mult);
            push_entry(&mut entries, ITEM_MINISHARK, 350_000, mult);
        }
        NPC_DRYAD => {
            push_entry(&mut entries, ITEM_PURIFICATION_POWDER, 75, mult);
            push_entry(&mut entries, ITEM_SUNFLOWER, 50, mult);
            push_entry(&mut entries, ITEM_ACORN, 20, mult);
        }
        NPC_DEMOLITIONIST => {
            push_entry(&mut entries, ITEM_BOMB, 100, mult);
            push_entry(&mut entries, ITEM_DYNAMITE, 2_000, mult);
            push_entry(&mut entries, ITEM_GRENADE, 75, mult);
        }
        NPC_GOBLIN_TINKERER => {
            push_entry(&mut entries, ITEM_ROCKET_BOOTS, 50_000, mult);
            push_entry(&mut entries, ITEM_TINKERERS_WORKSHOP, 100_000, mult);
            push_entry(&mut entries, ITEM_RULER, 10_000, mult);
        }
        NPC_MECHANIC => {
            push_entry(&mut entries, ITEM_WIRE, 5, mult);
            push_entry(&mut entries, ITEM_WRENCH, 5_000, mult);
            push_entry(&mut entries, ITEM_WIRE_CUTTER, 5_000, mult);
            push_entry(&mut entries, ITEM_MECHANICS_ROD, 200_000, mult);
        }
        NPC_WIZARD => {
            push_entry(&mut entries, ITEM_CRYSTAL_BALL, 100_000, mult);
            push_entry(&mut entries, ITEM_SPELL_TOME, 50_000, mult);
        }
        NPC_STEAMPUNKER => {
            if ctx.hardmode {
                push_entry(&mut entries, ITEM_CLENTAMINATOR, 750_000, mult);
                push_entry(&mut entries, ITEM_GREEN_SOLUTION, 2_500, mult);
                push_entry(&mut entries, ITEM_TELEPORTER, 100_000, mult);
                push_entry(&mut entries, ITEM_ROCKET_I, 50, mult);
            }
        }
        NPC_WITCH_DOCTOR => {
            push_entry(&mut entries, ITEM_IMBUING_STATION, 100_000, mult);
            if ctx.hardmode && ctx.biome == TownBiome::Jungle && !ctx.is_day {
                push_entry(&mut entries, ITEM_LEAF_WINGS, 1_000_000, mult);
            }
        }
        NPC_CYBORG => {
            push_entry(&mut entries, ITEM_ROCKET_I, 50, mult);
        }
        NPC_TRUFFLE => {
            push_entry(&mut entries, ITEM_AUTOHAMMER, 500_000, mult);
        }
        NPC_NURSE => {
            entries = ShopInventory::nurse().entries;
        }
        NPC_GUIDE | NPC_CLOTHIER | NPC_ANGLER => {}
        _ => {
            supported = false;
            entries = ShopInventory::starter_for(npc).entries;
        }
    }

    if supported && ctx.happiness_price_mult.is_finite() && ctx.happiness_price_mult <= 0.90 {
        let pylon = pylon_for_biome(ctx.biome);
        entries.push(ShopEntry::new(pylon, round_to_u32(1_000_000.0 * mult)));
    }

    ShopInventory::new(entries)
}

fn biome_phrase(biome: TownBiome) -> &'static str {
    match biome {
        TownBiome::Forest => "the forest air is calm",
        TownBiome::Snow => "the snow crunches underfoot",
        TownBiome::Desert => "the desert wind is dry",
        TownBiome::Jungle => "the jungle hums with life",
        TownBiome::Ocean => "the ocean breeze carries salt",
        TownBiome::Underground => "the cavern echoes softly",
        TownBiome::Hallow => "the hallowed ground glows",
        TownBiome::Mushroom => "the mushroom spores drift lazily",
    }
}

/// Short contextual greeting for a town NPC.
pub fn npc_greeting(
    npc: NpcId,
    biome: TownBiome,
    is_day: bool,
    is_blood_moon: bool,
    hardmode: bool,
) -> &'static str {
    if is_blood_moon {
        return match npc.get() {
            NPC_MERCHANT => "Lock the doors and count your coins carefully tonight.",
            NPC_NURSE => "Stay indoors; I will patch up anyone who comes back hurt.",
            NPC_ARMS_DEALER => "Keep your weapon ready and your powder dry.",
            NPC_DRYAD => "The red moon stirs the world's darker roots.",
            NPC_GUIDE => "Something feels wrong in the night air. Stay alert.",
            NPC_DEMOLITIONIST => "Perfect night for a loud surprise, eh?",
            NPC_GOBLIN_TINKERER => "I can reforge by lantern light, but keep watch.",
            NPC_WIZARD => "The moon's glow is twisted tonight.",
            NPC_MECHANIC => "The wires are humming strangely under this moon.",
            NPC_STEAMPUNKER => "Blood moon or not, progress does not stop.",
            NPC_WITCH_DOCTOR => "The spirits are restless; do not wander alone.",
            NPC_CYBORG => "Hostile signatures detected. Recommend immediate shelter.",
            NPC_TRUFFLE => "Even the mushrooms seem nervous tonight.",
            NPC_ANGLER => "No fishing tonight; the water feels wrong.",
            NPC_CLOTHIER => "A red moon is terrible for business.",
            _ => "The night feels unusually dangerous.",
        };
    }
    let biome_line = biome_phrase(biome);
    match npc.get() {
        NPC_GUIDE => {
            if hardmode {
                "The world has changed, but a guide's advice still helps."
            } else {
                "Need help crafting? Show me a material and I'll point you to recipes."
            }
        }
        NPC_MERCHANT => {
            if is_day {
                "Torches and rope for sale, and the forest welcomes trade."
            } else {
                "The shop stays open through the night; mind the mining gear."
            }
        }
        NPC_NURSE => {
            if hardmode {
                "Hardmode wounds hurt more, but my rates are still fair."
            } else {
                "Low on health? I can patch you up and clear a few ailments."
            }
        }
        NPC_ARMS_DEALER => "Guns and ammunition are right here; mind the recoil.",
        NPC_DRYAD => "Purification powder keeps the corruption in check.",
        NPC_DEMOLITIONIST => {
            if is_day {
                "Bombs, dynamite, and grenades. Handle with care."
            } else {
                "Night blasting is still blasting. What do you need?"
            }
        }
        NPC_GOBLIN_TINKERER => "Bring me an item and I'll give it a new prefix, for a price.",
        NPC_WIZARD => "A crystal ball and spell tomes; magic rewards preparation.",
        NPC_MECHANIC => "Wires, wrenches, and cutters speak for themselves.",
        NPC_STEAMPUNKER => {
            if hardmode {
                "The Clentaminator can reshape the land itself."
            } else {
                "Come back when the world has entered a new age."
            }
        }
        NPC_WITCH_DOCTOR => {
            if biome == TownBiome::Jungle && hardmode && !is_day {
                "The jungle night favors swift flight, if you have the coin."
            } else {
                "The jungle keeps its secrets; I sell what you need to find them."
            }
        }
        NPC_CYBORG => "Rockets in stock. Efficiency is everything.",
        NPC_TRUFFLE => "The glowing mushrooms are lovely, aren't they?",
        NPC_ANGLER => {
            if is_day {
                "Great weather for fishing. Bring a decent rod."
            } else {
                "Night fishing can be rewarding, if you keep your line steady."
            }
        }
        NPC_CLOTHIER => "Fine cloth makes fine armor. Browse at your leisure.",
        _ => biome_line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::{Ingredient, Recipe, RecipeGroup};
    use alloc::vec;
    use tr_core::{ItemId, PrefixId};

    fn item(raw: u16) -> ItemId {
        ItemId::new(raw).unwrap()
    }

    fn npc(raw: u16) -> NpcId {
        NpcId::new(raw).unwrap()
    }

    fn prefix(raw: u8) -> PrefixId {
        PrefixId::new(raw).unwrap()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.0001
    }

    #[test]
    fn iconic_prefix_stats_and_value_multipliers() {
        let legendary = prefix_stats(prefix(81)).unwrap();
        assert_eq!(legendary.name, "Legendary");
        assert_eq!(legendary.category, PrefixCategory::Melee);
        assert!(close(legendary.damage_mult, 1.15));
        assert!(close(legendary.speed_mult, 1.10));
        assert_eq!(legendary.crit_bonus, 5);
        assert!(close(legendary.size_mult, 1.10));
        assert!(close(legendary.knockback_mult, 1.15));
        assert!(close(legendary.value_mult, 2.10));

        let unreal = prefix_stats(prefix(82)).unwrap();
        assert_eq!(unreal.name, "Unreal");
        assert_eq!(unreal.category, PrefixCategory::Ranged);
        assert!(close(unreal.damage_mult, 1.15));
        assert!(close(unreal.velocity_mult, 1.10));
        assert!(close(unreal.knockback_mult, 1.15));
        assert!(close(unreal.value_mult, 2.10));

        let mythical = prefix_stats(prefix(83)).unwrap();
        assert_eq!(mythical.name, "Mythical");
        assert_eq!(mythical.category, PrefixCategory::Magic);
        assert!(close(mythical.mana_cost_mult, 0.90));
        assert!(close(mythical.value_mult, 2.10));

        let warding = prefix_stats(prefix(65)).unwrap();
        assert_eq!(warding.defense_bonus, 4);
        assert!(close(warding.value_mult, 1.20));
        let menacing = prefix_stats(prefix(72)).unwrap();
        assert!(close(menacing.damage_mult, 1.04));
        let lucky = prefix_stats(prefix(68)).unwrap();
        assert_eq!(lucky.crit_bonus, 4);
        let quick = prefix_stats(prefix(76)).unwrap();
        assert!(close(quick.move_speed_mult, 1.04));
        let violent = prefix_stats(prefix(80)).unwrap();
        assert!(close(violent.melee_speed_mult, 1.04));
        let armored = prefix_stats(prefix(64)).unwrap();
        assert_eq!(armored.defense_bonus, 3);
        let guarding = prefix_stats(prefix(63)).unwrap();
        assert_eq!(guarding.defense_bonus, 2);
        let arcane = prefix_stats(prefix(66)).unwrap();
        assert_eq!(arcane.mana_bonus, 20);

        assert!(prefix_stats(prefix(0)).is_none());
        assert!(prefix_stats(prefix(31)).is_some());
        assert!(prefix_stats(prefix(34)).is_some());
    }

    #[test]
    fn goblin_reforge_cost_scales_with_prefix_and_happiness() {
        // 1000 * 2.1 / 3 = 700; 700 * 0.85 = 595
        assert_eq!(reforge_cost_copper(1_000, prefix(81), 0.85), 595);
        // No current prefix: 1000 / 3 rounds to 333.
        assert_eq!(reforge_cost_copper(1_000, None, 1.0), 333);
        // Broken value multiplier 0.45: 1000 * 0.45 / 3 = 150.
        assert_eq!(reforge_cost_copper(1_000, Some(prefix(39)), 1.0), 150);
        // Out-of-range multiplier is clamped to the town shop envelope.
        assert_eq!(reforge_cost_copper(1_000, None, 0.10), 250);
        assert_eq!(reforge_cost_copper(1_000, None, 9.0), 500);
    }

    #[test]
    fn roll_reforge_is_category_valid_and_never_repeats() {
        let mut rng = ReforgeRng::new(0xC0FFEE);
        for category in [
            PrefixCategory::Melee,
            PrefixCategory::Ranged,
            PrefixCategory::Magic,
            PrefixCategory::Accessory,
        ] {
            let mut current = roll_reforge(category, None, &mut rng);
            let stats = prefix_stats(current).unwrap();
            assert!(category_allows(category, stats.category));
            for _ in 0..200 {
                let next = roll_reforge(category, Some(current), &mut rng);
                assert_ne!(next, current);
                let next_stats = prefix_stats(next).unwrap();
                assert!(category_allows(category, next_stats.category));
                current = next;
            }
        }

        let accessory_pool = prefixes_for_category(PrefixCategory::Accessory);
        assert_eq!(accessory_pool.len(), 8);
        let melee_pool = prefixes_for_category(PrefixCategory::Melee);
        assert!(melee_pool.contains(&prefix(81)));
        assert!(!melee_pool.contains(&prefix(65)));
    }

    #[test]
    fn nurse_quote_includes_debuffs_progression_and_happiness() {
        let basic = quote_nurse_heal(200, 0, ProgressionTier::PreHardmode, 1.0);
        assert_eq!(basic.base_cost_copper, 150);
        assert_eq!(basic.cost_copper, 150);

        let debuffs = quote_nurse_heal(200, 2, ProgressionTier::Hardmode, 1.0);
        // 200 * 0.75 * 1.5 = 225; + 1500 = 1725.
        assert_eq!(debuffs.base_cost_copper, 1_725);
        assert_eq!(debuffs.cost_copper, 1_725);

        let post_golem = quote_nurse_heal(200, 0, ProgressionTier::PostGolem, 0.8);
        // 200 * 0.75 * 3 = 450; * 0.8 = 360.
        assert_eq!(post_golem.base_cost_copper, 450);
        assert_eq!(post_golem.cost_copper, 360);
        assert!(close(post_golem.happiness_price_mult, 0.8));

        let derived = ProgressionTier::from_progress(true, false, false);
        assert_eq!(derived, ProgressionTier::Hardmode);
        assert_eq!(
            ProgressionTier::from_progress(true, true, false),
            ProgressionTier::PostPlantera
        );
        assert_eq!(
            ProgressionTier::from_progress(true, true, true),
            ProgressionTier::PostGolem
        );
        assert_eq!(
            ProgressionTier::from_progress(false, true, true),
            ProgressionTier::PreHardmode
        );
    }

    #[test]
    fn guide_finds_recipes_using_material_and_groups() {
        let registry = RecipeRegistry::starter_vanilla_recipes();
        let wood = guide_recipes_using(&registry, item(9));
        assert_eq!(wood, vec![0, 1, 2, 3, 5, 6, 7, 8, 9]);
        // Alternate wood accepted through the wood recipe group.
        let boreal = guide_recipes_using(&registry, item(619));
        assert_eq!(boreal, wood);
        // Loose material used by torch and furnace only.
        let gel = guide_recipes_using(&registry, item(23));
        assert_eq!(gel, vec![1]);

        let mut custom = RecipeRegistry::new();
        custom.register_group(RecipeGroup::new(7, "TestOre", vec![item(100), item(101)]));
        let bound =
            Recipe::new(0, item(200), 1).with_ingredients(vec![Ingredient::new(item(100), 2)]);
        custom.register_with_groups(bound, &[(0, 7)]);
        assert_eq!(guide_recipes_using(&custom, item(101)), vec![0]);
        assert!(guide_recipes_using(&custom, item(102)).is_empty());
    }

    fn has_item(shop: &ShopInventory, raw: u16) -> bool {
        shop.entries()
            .iter()
            .any(|entry| entry.item_id.get() == raw)
    }

    #[test]
    fn dynamic_shops_are_progression_and_biome_gated() {
        let mut ctx = ShopWorldContext::default();
        let merchant = build_npc_shop(npc(17), &ctx);
        for id in [8, 965, 87, 35, 1991, 28] {
            assert!(has_item(&merchant, id), "merchant missing {id}");
        }
        assert!(!has_item(&merchant, 88));
        ctx.is_day = false;
        let night_merchant = build_npc_shop(npc(17), &ctx);
        assert!(has_item(&night_merchant, 88));

        let arms = build_npc_shop(npc(19), &ctx);
        assert!(has_item(&arms, 95));
        assert!(has_item(&arms, 97));
        assert!(has_item(&arms, 98));
        let dryad = build_npc_shop(npc(20), &ctx);
        assert!(has_item(&dryad, 66));
        assert!(has_item(&dryad, 63));
        assert!(has_item(&dryad, 27));
        let demo = build_npc_shop(npc(38), &ctx);
        assert!(has_item(&demo, 166));
        assert!(has_item(&demo, 167));
        assert!(has_item(&demo, 168));
        let goblin = build_npc_shop(npc(107), &ctx);
        assert!(has_item(&goblin, 128));
        assert!(has_item(&goblin, 398));
        assert!(has_item(&goblin, 486));
        let mechanic = build_npc_shop(npc(124), &ctx);
        assert!(has_item(&mechanic, 530));
        assert!(has_item(&mechanic, 509));
        assert!(has_item(&mechanic, 510));
        assert!(has_item(&mechanic, 2289));
        let wizard = build_npc_shop(npc(108), &ctx);
        assert!(has_item(&wizard, 487));
        assert!(has_item(&wizard, 531));

        // Steampunker requires Hardmode for the Clentaminator line.
        let pre_steam = build_npc_shop(npc(178), &ShopWorldContext::default());
        assert!(!has_item(&pre_steam, 779));
        let hard_ctx = ShopWorldContext::new(TownBiome::Forest, true, true, 1.0);
        let steam = build_npc_shop(npc(178), &hard_ctx);
        for id in [779, 780, 1430, 771] {
            assert!(has_item(&steam, id), "steampunker missing {id}");
        }

        // Witch Doctor sells Leaf Wings only in a Hardmode Jungle night.
        let jungle_night = ShopWorldContext::new(TownBiome::Jungle, false, true, 1.0);
        let witch_night = build_npc_shop(npc(228), &jungle_night);
        assert!(has_item(&witch_night, 1165));
        assert!(has_item(&witch_night, 1430));
        let jungle_day = ShopWorldContext::new(TownBiome::Jungle, true, true, 1.0);
        assert!(!has_item(&build_npc_shop(npc(228), &jungle_day), 1165));
        let forest_night = ShopWorldContext::new(TownBiome::Forest, false, true, 1.0);
        assert!(!has_item(&build_npc_shop(npc(228), &forest_night), 1165));
        let pre_jungle_night = ShopWorldContext::new(TownBiome::Jungle, false, false, 1.0);
        assert!(!has_item(
            &build_npc_shop(npc(228), &pre_jungle_night),
            1165
        ));

        let cyborg = build_npc_shop(npc(209), &hard_ctx);
        assert!(has_item(&cyborg, 771));
        let truffle = build_npc_shop(npc(160), &hard_ctx);
        assert!(has_item(&truffle, 1551));
    }

    #[test]
    fn shop_prices_apply_happiness_and_pylons_unlock_at_ninety_percent() {
        let discounted = ShopWorldContext::new(TownBiome::Forest, true, false, 0.80);
        let merchant = build_npc_shop(npc(17), &discounted);
        let torch = merchant
            .entries()
            .iter()
            .find(|entry| entry.item_id == item(8))
            .unwrap();
        assert_eq!(torch.base_price_copper, 40);
        assert_eq!(merchant.price_for(0, 1.0), 40);
        assert!(has_item(&merchant, ITEM_FOREST_PYLON));

        let neutral = ShopWorldContext::new(TownBiome::Forest, true, false, 0.95);
        assert!(!has_item(
            &build_npc_shop(npc(17), &neutral),
            ITEM_FOREST_PYLON
        ));

        let boundary = ShopWorldContext::new(TownBiome::Desert, true, false, 0.90);
        assert!(has_item(
            &build_npc_shop(npc(17), &boundary),
            ITEM_DESERT_PYLON
        ));

        let jungle = ShopWorldContext::new(TownBiome::Jungle, true, false, 0.85);
        assert!(has_item(
            &build_npc_shop(npc(17), &jungle),
            ITEM_JUNGLE_PYLON
        ));
    }

    #[test]
    fn greetings_are_contextual_and_non_empty() {
        let guide = npc(22);
        let day = npc_greeting(guide, TownBiome::Forest, true, false, false);
        let blood = npc_greeting(guide, TownBiome::Forest, true, true, false);
        let hard = npc_greeting(guide, TownBiome::Forest, true, false, true);
        assert!(!day.is_empty());
        assert!(!blood.is_empty());
        assert!(!hard.is_empty());
        assert_ne!(day, blood);
        assert_ne!(day, hard);

        for raw in [
            17, 18, 19, 20, 22, 38, 54, 107, 108, 124, 160, 178, 209, 228, 369,
        ] {
            for biome in [
                TownBiome::Forest,
                TownBiome::Snow,
                TownBiome::Desert,
                TownBiome::Jungle,
                TownBiome::Ocean,
                TownBiome::Underground,
                TownBiome::Hallow,
                TownBiome::Mushroom,
            ] {
                assert!(!npc_greeting(npc(raw), biome, true, false, false).is_empty());
                assert!(!npc_greeting(npc(raw), biome, false, true, true).is_empty());
            }
        }
        let witch = npc(228);
        let jungle_night = npc_greeting(witch, TownBiome::Jungle, false, false, true);
        let forest_day = npc_greeting(witch, TownBiome::Forest, true, false, false);
        assert_ne!(jungle_night, forest_day);
    }
}
