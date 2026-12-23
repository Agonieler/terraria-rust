//! Deterministic vanilla loot and drop table engine for Terraria 1.4.6.2.
//!
//! This module is `no_std` + `alloc` only. All randomness flows through an
//! explicit [`LootRng`] so rolls remain reproducible across platforms.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use tr_core::{ItemId, NpcId};

use crate::combat::DifficultyMode;
use crate::inventory::ItemStack;

/// Maximum stack size used for ordinary generated item stacks.
pub const DEFAULT_MAX_STACK: u16 = 999;
/// Maximum stack size used for split coin stacks.
pub const COIN_MAX_STACK: u16 = 100;

const COPPER_PER_SILVER: u64 = 100;
const SILVER_PER_GOLD: u64 = 100;
const GOLD_PER_PLATINUM: u64 = 100;
const COPPER_PER_GOLD: u64 = COPPER_PER_SILVER * SILVER_PER_GOLD;
const COPPER_PER_PLATINUM: u64 = COPPER_PER_GOLD * GOLD_PER_PLATINUM;

const fn item_id(raw: u16) -> ItemId {
    match ItemId::new(raw) {
        Ok(id) => id,
        Err(_) => ItemId::MIN,
    }
}

const fn npc_id(raw: u16) -> NpcId {
    match NpcId::new(raw) {
        Ok(id) => id,
        Err(_) => NpcId::MIN,
    }
}

// ---------------------------------------------------------------------------
// Item and NPC ID constants (vanilla 1.4.6.2)
// ---------------------------------------------------------------------------

/// Copper Coin (item ID 71).
pub const ITEM_COPPER_COIN: ItemId = item_id(71);
/// Silver Coin (item ID 72).
pub const ITEM_SILVER_COIN: ItemId = item_id(72);
/// Gold Coin (item ID 73).
pub const ITEM_GOLD_COIN: ItemId = item_id(73);
/// Platinum Coin (item ID 74).
pub const ITEM_PLATINUM_COIN: ItemId = item_id(74);

/// Wood.
pub const ITEM_WOOD: ItemId = item_id(9);
/// Stone Block.
pub const ITEM_STONE_BLOCK: ItemId = item_id(3);
/// Torch.
pub const ITEM_TORCH: ItemId = item_id(8);
/// Gel.
pub const ITEM_GEL: ItemId = item_id(23);
/// Lens.
pub const ITEM_LENS: ItemId = item_id(43);
/// Rotten Chunk.
pub const ITEM_ROTTEN_CHUNK: ItemId = item_id(68);
/// Vertebra.
pub const ITEM_VERTEBRA: ItemId = item_id(69);
/// Worm Tooth.
pub const ITEM_WORM_TOOTH: ItemId = item_id(70);
/// Bone.
pub const ITEM_BONE: ItemId = item_id(154);
/// Feather.
pub const ITEM_FEATHER: ItemId = item_id(320);
/// Shackle.
pub const ITEM_SHACKLE: ItemId = item_id(221);
/// Zombie Arm.
pub const ITEM_ZOMBIE_ARM: ItemId = item_id(258);
/// Dual Hook (Mimic drop).
pub const ITEM_DUAL_HOOK: ItemId = item_id(498);
/// Slime Staff.
pub const ITEM_SLIME_STAFF: ItemId = item_id(1309);
/// Rod of Discord.
pub const ITEM_ROD_OF_DISCORD: ItemId = item_id(1326);
/// The Undertaker.
pub const ITEM_UNDERTAKER: ItemId = item_id(98);
/// Musket.
pub const ITEM_MUSKET: ItemId = item_id(99);

/// Lesser Healing Potion.
pub const ITEM_LESSER_HEALING_POTION: ItemId = item_id(28);
/// Mana Potion.
pub const ITEM_MANA_POTION: ItemId = item_id(1897);
/// Glowstick.
pub const ITEM_GLOWSTICK: ItemId = item_id(282);
/// Rope.
pub const ITEM_ROPE: ItemId = item_id(965);
/// Bomb.
pub const ITEM_BOMB: ItemId = item_id(168);
/// Acorn.
pub const ITEM_ACORN: ItemId = item_id(27);

/// Copper Ore.
pub const ITEM_COPPER_ORE: ItemId = item_id(12);
/// Iron Ore.
pub const ITEM_IRON_ORE: ItemId = item_id(11);
/// Gold Ore.
pub const ITEM_GOLD_ORE: ItemId = item_id(13);
/// Silver Ore.
pub const ITEM_SILVER_ORE: ItemId = item_id(14);
/// Copper Bar.
pub const ITEM_COPPER_BAR: ItemId = item_id(20);
/// Iron Bar.
pub const ITEM_IRON_BAR: ItemId = item_id(22);
/// Silver Bar.
pub const ITEM_SILVER_BAR: ItemId = item_id(21);
/// Gold Bar.
pub const ITEM_GOLD_BAR: ItemId = item_id(19);
/// Demonite Ore.
pub const ITEM_DEMONITE_ORE: ItemId = item_id(56);
/// Crimtane Ore.
pub const ITEM_CRIMITANE_ORE: ItemId = item_id(880);
/// Shadow Scale.
pub const ITEM_SHADOW_SCALE: ItemId = item_id(86);
/// Tissue Sample.
pub const ITEM_TISSUE_SAMPLE: ItemId = item_id(133);
/// Cobalt Ore.
pub const ITEM_COBALT_ORE: ItemId = item_id(381);
/// Mythril Ore.
pub const ITEM_MYTHRIL_ORE: ItemId = item_id(365);
/// Adamantite Ore.
pub const ITEM_ADAMANTITE_ORE: ItemId = item_id(366);
/// Titanium Ore.
pub const ITEM_TITANIUM_ORE: ItemId = item_id(1104);
/// Hallowed Bar.
pub const ITEM_HALLOWED_BAR: ItemId = item_id(1225);
/// Luminite.
pub const ITEM_LUMINITE: ItemId = item_id(3460);

// Shadow Orb / Crimson Heart reward pool.
/// Ball O' Hurt.
pub const ITEM_BALL_O_HURT: ItemId = item_id(162);
/// The Meatball.
pub const ITEM_THE_MEATBALL: ItemId = item_id(801);
/// Band of Regeneration.
pub const ITEM_BAND_OF_REGENERATION: ItemId = item_id(49);
/// Magic Missile.
pub const ITEM_MAGIC_MISSILE: ItemId = item_id(113);
/// Vilethorn.
pub const ITEM_VILETHORN: ItemId = item_id(64);
/// Crimson Rod.
pub const ITEM_CRIMSON_ROD: ItemId = item_id(125);
/// Starfury.
pub const ITEM_STARFURY: ItemId = item_id(65);
/// Shadow Orb light pet item.
pub const ITEM_SHADOW_ORB: ItemId = item_id(180);

// Boss drops / treasure bag contents / relics.
pub const ITEM_SLIMY_SADDLE: ItemId = item_id(2493);
pub const ITEM_SLIME_HOOK: ItemId = item_id(2585);
pub const ITEM_ROYAL_GEL: ItemId = item_id(3090);
pub const ITEM_SHIELD_OF_CTHULHU: ItemId = item_id(3098);
pub const ITEM_WORM_SCARF: ItemId = item_id(3222);
pub const ITEM_BRAIN_OF_CONFUSION: ItemId = item_id(3223);
pub const ITEM_BEE_WAX: ItemId = item_id(1128);
pub const ITEM_HONEY_COMB: ItemId = item_id(1129);
pub const ITEM_HIVE_PACK: ItemId = item_id(3336);
pub const ITEM_BOOK_OF_SKULLS: ItemId = item_id(1332);
pub const ITEM_SKELETRON_HAND: ItemId = item_id(1333);
pub const ITEM_BONE_GLOVE: ItemId = item_id(3245);
pub const ITEM_PWNHAMMER: ItemId = item_id(121);
pub const ITEM_WARRIOR_EMBLEM: ItemId = item_id(580);
pub const ITEM_RANGER_EMBLEM: ItemId = item_id(581);
pub const ITEM_SORCERER_EMBLEM: ItemId = item_id(582);
pub const ITEM_SUMMONER_EMBLEM: ItemId = item_id(583);
pub const ITEM_DEMON_HEART: ItemId = item_id(3335);
pub const ITEM_SOUL_OF_MIGHT: ItemId = item_id(546);
pub const ITEM_SOUL_OF_FRIGHT: ItemId = item_id(547);
pub const ITEM_SOUL_OF_SIGHT: ItemId = item_id(548);
pub const ITEM_MECHANICAL_BATTERY_PIECE: ItemId = item_id(3358);
pub const ITEM_MECHANICAL_WHEEL_PIECE: ItemId = item_id(3357);
pub const ITEM_MECHANICAL_SKULL_PIECE: ItemId = item_id(3359);
pub const ITEM_TEMPLE_KEY: ItemId = item_id(1145);
pub const ITEM_SPORE_SAC: ItemId = item_id(3338);
pub const ITEM_BEETLE_HUSK: ItemId = item_id(1248);
pub const ITEM_PICKSAW: ItemId = item_id(1295);
pub const ITEM_SHINY_STONE: ItemId = item_id(3339);
pub const ITEM_FLAIRON: ItemId = item_id(1122);
pub const ITEM_SHRIMPY_TRUFFLE: ItemId = item_id(3360);
pub const ITEM_ANCIENT_MANIPULATOR: ItemId = item_id(3544);
pub const ITEM_MEOWMERE: ItemId = item_id(3065);
pub const ITEM_SDMG: ItemId = item_id(1553);
pub const ITEM_PORTAL_GUN: ItemId = item_id(3384);
pub const ITEM_VOLATILE_GELATIN: ItemId = item_id(4985);
pub const ITEM_GELATINOUS_PILLION: ItemId = item_id(4986);
pub const ITEM_SOARING_INSIGNIA: ItemId = item_id(4983);
pub const ITEM_TERRAPRISMA: ItemId = item_id(4952);
pub const ITEM_EYEBRELLA: ItemId = item_id(5111);
pub const ITEM_LUCY_THE_AXE: ItemId = item_id(5112);

// Gems and biome crate items.
pub const ITEM_AMETHYST: ItemId = item_id(181);
pub const ITEM_TOPAZ: ItemId = item_id(180);
pub const ITEM_SAPPHIRE: ItemId = item_id(177);
pub const ITEM_EMERALD: ItemId = item_id(179);
pub const ITEM_RUBY: ItemId = item_id(178);
pub const ITEM_DIAMOND: ItemId = item_id(182);
pub const ITEM_BOREAL_WOOD: ItemId = item_id(2504);
pub const ITEM_ICE_BLOCK: ItemId = item_id(664);
pub const ITEM_RICH_MAHOGANY: ItemId = item_id(620);
pub const ITEM_SAND_BLOCK: ItemId = item_id(169);
pub const ITEM_CORAL: ItemId = item_id(336);
pub const ITEM_CRYSTAL_SHARD: ItemId = item_id(502);
pub const ITEM_SOUL_OF_LIGHT: ItemId = item_id(501);
pub const ITEM_SOUL_OF_NIGHT: ItemId = item_id(520);
pub const ITEM_ECTOPLASM: ItemId = item_id(524);

// Vanilla enemy NPC IDs.
pub const NPC_BLUE_SLIME: NpcId = npc_id(1);
pub const NPC_DEMON_EYE: NpcId = npc_id(2);
pub const NPC_ZOMBIE: NpcId = npc_id(3);
pub const NPC_EATER_OF_SOULS: NpcId = npc_id(6);
pub const NPC_SKELETON: NpcId = npc_id(21);
pub const NPC_HARPY: NpcId = npc_id(48);
pub const NPC_MIMIC: NpcId = npc_id(85);
pub const NPC_CHAOS_ELEMENTAL: NpcId = npc_id(120);

// Vanilla boss NPC IDs.
pub const NPC_KING_SLIME: NpcId = npc_id(50);
pub const NPC_EYE_OF_CTHULHU: NpcId = npc_id(4);
pub const NPC_EATER_OF_WORLDS: NpcId = npc_id(13);
pub const NPC_BRAIN_OF_CTHULHU: NpcId = npc_id(266);
pub const NPC_QUEEN_BEE: NpcId = npc_id(222);
pub const NPC_SKELETRON: NpcId = npc_id(35);
pub const NPC_WALL_OF_FLESH: NpcId = npc_id(113);
pub const NPC_THE_DESTROYER: NpcId = npc_id(134);
pub const NPC_THE_TWINS: NpcId = npc_id(125);
pub const NPC_SKELETRON_PRIME: NpcId = npc_id(127);
pub const NPC_PLANTERA: NpcId = npc_id(262);
pub const NPC_GOLEM: NpcId = npc_id(245);
pub const NPC_DUKE_FISHRON: NpcId = npc_id(370);
pub const NPC_LUNATIC_CULTIST: NpcId = npc_id(439);
pub const NPC_MOON_LORD: NpcId = npc_id(398);
pub const NPC_QUEEN_SLIME: NpcId = npc_id(657);
pub const NPC_EMPRESS_OF_LIGHT: NpcId = npc_id(636);
pub const NPC_DEERCLOPS: NpcId = npc_id(668);

// ---------------------------------------------------------------------------
// Deterministic PRNG
// ---------------------------------------------------------------------------

/// Deterministic xorshift64* generator seeded through splitmix64.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LootRng {
    state: u64,
}

impl LootRng {
    /// Seed the generator, mixing the seed with splitmix64 so nearby seeds
    /// produce unrelated streams. A zero state is replaced with a nonzero one.
    pub fn new(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        if z == 0 {
            z = 0x9E37_79B9_7F4A_7C15;
        }
        Self { state: z }
    }

    /// Alias for [`Self::new`].
    pub fn from_seed(seed: u64) -> Self {
        Self::new(seed)
    }

    /// Current internal state, useful for snapshotting deterministic streams.
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Advance and return the next 64-bit xorshift64* output.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Return a uniform float in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (1.0 / 16_777_216.0)
    }

    /// Return a uniform value in `[0, upper)`. Returns `0` when `upper == 0`.
    pub fn gen_range_u64(&mut self, upper: u64) -> u64 {
        if upper <= 1 {
            return 0;
        }
        let threshold = upper.wrapping_neg() % upper;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % upper;
            }
        }
    }

    /// Return a uniform value in `[0, upper)`. Returns `0` when `upper == 0`.
    pub fn gen_range_u32(&mut self, upper: u32) -> u32 {
        if upper <= 1 {
            return 0;
        }
        self.gen_range_u64(u64::from(upper)) as u32
    }

    /// Return a uniform value in `[0, upper)`. Returns `0` when `upper == 0`.
    pub fn gen_range_u16(&mut self, upper: u16) -> u16 {
        if upper <= 1 {
            return 0;
        }
        self.gen_range_u64(u64::from(upper)) as u16
    }
}

// ---------------------------------------------------------------------------
// Vanilla player luck
// ---------------------------------------------------------------------------

/// Vanilla luck clamp bounds.
pub const LUCK_MIN: f32 = -0.7;
/// Vanilla luck clamp upper bound.
pub const LUCK_MAX: f32 = 1.5;

/// Torch luck contribution bounds.
pub const TORCH_LUCK_MIN: f32 = -0.3;
/// Torch luck contribution upper bound.
pub const TORCH_LUCK_MAX: f32 = 0.2;

/// Luck potion tier contribution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LuckPotion {
    /// No luck potion active.
    #[default]
    None,
    /// Lesser Luck Potion (+0.1).
    Lesser,
    /// Luck Potion (+0.2).
    Regular,
    /// Greater Luck Potion (+0.3).
    Greater,
}

impl LuckPotion {
    /// Contribution to the player's total luck.
    pub const fn bonus(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Lesser => 0.1,
            Self::Regular => 0.2,
            Self::Greater => 0.3,
        }
    }
}

/// Aggregate of the vanilla 1.4.6.2 player luck sources.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerLuck {
    /// Torch luck, clamped to `[-0.3, 0.2]` when evaluated.
    pub torch_luck: f32,
    /// Garden Gnome (+0.2).
    pub garden_gnome: bool,
    /// Ladybug (+0.2).
    pub ladybug: bool,
    /// Luck potion tier (None / +0.1 / +0.2 / +0.3).
    pub luck_potion: LuckPotion,
    /// Coin luck from thrown coins, clamped to `[0.0, 0.2]`.
    pub coin_luck: f32,
    /// Galaxy Pearl (+0.03).
    pub galaxy_pearl: bool,
    /// Lantern Night (+0.3).
    pub lantern_night: bool,
}

impl PlayerLuck {
    /// Construct a neutral luck state (all sources zero/inactive).
    pub const fn new() -> Self {
        Self {
            torch_luck: 0.0,
            garden_gnome: false,
            ladybug: false,
            luck_potion: LuckPotion::None,
            coin_luck: 0.0,
            galaxy_pearl: false,
            lantern_night: false,
        }
    }

    /// Set torch luck contribution.
    pub const fn with_torch_luck(mut self, torch_luck: f32) -> Self {
        self.torch_luck = torch_luck;
        self
    }

    /// Set whether a Garden Gnome is nearby.
    pub const fn with_garden_gnome(mut self, active: bool) -> Self {
        self.garden_gnome = active;
        self
    }

    /// Set whether a Ladybug is nearby.
    pub const fn with_ladybug(mut self, active: bool) -> Self {
        self.ladybug = active;
        self
    }

    /// Set the active luck potion tier.
    pub const fn with_luck_potion(mut self, potion: LuckPotion) -> Self {
        self.luck_potion = potion;
        self
    }

    /// Set coin luck.
    pub const fn with_coin_luck(mut self, coin_luck: f32) -> Self {
        self.coin_luck = coin_luck;
        self
    }

    /// Set whether a Galaxy Pearl has been consumed.
    pub const fn with_galaxy_pearl(mut self, active: bool) -> Self {
        self.galaxy_pearl = active;
        self
    }

    /// Set whether a Lantern Night is active.
    pub const fn with_lantern_night(mut self, active: bool) -> Self {
        self.lantern_night = active;
        self
    }

    /// Compute total vanilla luck, clamped to `[-0.7, 1.5]`.
    pub fn total(&self) -> f32 {
        let mut total = self.torch_luck;
        if self.garden_gnome {
            total += 0.2;
        }
        if self.ladybug {
            total += 0.2;
        }
        total += self.luck_potion.bonus();
        total += self.coin_luck.clamp(0.0, 0.2);
        if self.galaxy_pearl {
            total += 0.03;
        }
        if self.lantern_night {
            total += 0.3;
        }
        total.clamp(LUCK_MIN, LUCK_MAX)
    }
}

/// Roll `num / den` with vanilla luck applied.
///
/// Positive luck shrinks the effective denominator (`den / (1 + luck)`) and
/// negative luck enlarges it, matching Terraria's `RollLuck` behavior. Luck is
/// clamped to `[-0.7, 1.5]`.
pub fn roll_chance_with_luck(rng: &mut LootRng, num: u32, den: u32, luck: f32) -> bool {
    if num == 0 || den == 0 {
        return false;
    }
    if num >= den {
        return true;
    }
    let luck = if luck.is_nan() {
        0.0
    } else {
        luck.clamp(LUCK_MIN, LUCK_MAX)
    };
    if luck == 0.0 {
        return rng.gen_range_u32(den) < num;
    }
    let factor = 1.0 + luck;
    if factor <= 0.0 {
        return false;
    }
    let adjusted = (den as f32) / factor;
    let effective_den = if adjusted >= 1.0 {
        (adjusted + 0.5) as u32
    } else {
        1
    };
    if num >= effective_den {
        true
    } else {
        rng.gen_range_u32(effective_den) < num
    }
}

// ---------------------------------------------------------------------------
// Composable drop context, conditions, and rules
// ---------------------------------------------------------------------------

/// Biome flag bits for [`DropCondition::BiomeMask`].
pub const BIOME_FOREST: u32 = 1 << 0;
pub const BIOME_SNOW: u32 = 1 << 1;
pub const BIOME_DESERT: u32 = 1 << 2;
pub const BIOME_JUNGLE: u32 = 1 << 3;
pub const BIOME_OCEAN: u32 = 1 << 4;
pub const BIOME_CORRUPTION: u32 = 1 << 5;
pub const BIOME_CRIMSON: u32 = 1 << 6;
pub const BIOME_HALLOW: u32 = 1 << 7;
pub const BIOME_DUNGEON: u32 = 1 << 8;
pub const BIOME_UNDERGROUND: u32 = 1 << 9;
pub const BIOME_SPACE: u32 = 1 << 10;

/// Boss downed flag bits for [`DropCondition::DownedBossMask`].
pub const DOWNED_KING_SLIME: u32 = 1 << 0;
pub const DOWNED_EYE_OF_CTHULHU: u32 = 1 << 1;
pub const DOWNED_EATER_OF_WORLDS: u32 = 1 << 2;
pub const DOWNED_BRAIN_OF_CTHULHU: u32 = 1 << 3;
pub const DOWNED_QUEEN_BEE: u32 = 1 << 4;
pub const DOWNED_SKELETRON: u32 = 1 << 5;
pub const DOWNED_WALL_OF_FLESH: u32 = 1 << 6;
pub const DOWNED_PLANTERA: u32 = 1 << 7;
pub const DOWNED_GOLEM: u32 = 1 << 8;
pub const DOWNED_MOON_LORD: u32 = 1 << 9;

/// Context supplied to loot rolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropContext {
    /// World/player difficulty.
    pub difficulty: DifficultyMode,
    /// Whether the world is in Hardmode.
    pub hardmode: bool,
    /// Effective player luck.
    pub player_luck: f32,
    /// Active biome flags.
    pub biome_flags: u32,
    /// Whether it is daytime.
    pub is_day: bool,
    /// Whether a Blood Moon is active.
    pub is_blood_moon: bool,
    /// Whether a Solar Eclipse is active.
    pub is_eclipse: bool,
    /// Bitmask of defeated bosses.
    pub downed_bosses: u32,
    /// Number of players contributing to the roll.
    pub player_count: u16,
}

impl Default for DropContext {
    fn default() -> Self {
        Self {
            difficulty: DifficultyMode::Classic,
            hardmode: false,
            player_luck: 0.0,
            biome_flags: 0,
            is_day: true,
            is_blood_moon: false,
            is_eclipse: false,
            downed_bosses: 0,
            player_count: 1,
        }
    }
}

impl DropContext {
    /// Construct a default context for a given difficulty.
    pub fn new(difficulty: DifficultyMode) -> Self {
        Self {
            difficulty,
            ..Self::default()
        }
    }

    /// Return true when the context is Expert or Master.
    pub fn is_expert_or_master(&self) -> bool {
        matches!(
            self.difficulty,
            DifficultyMode::Expert | DifficultyMode::Master
        )
    }

    /// Return true when the context is Master.
    pub fn is_master(&self) -> bool {
        self.difficulty == DifficultyMode::Master
    }
}

/// Predicate guarding a [`DropRule`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropCondition {
    /// Always true.
    Always,
    /// Classic or Journey difficulty.
    ClassicOnly,
    /// Expert or Master difficulty.
    ExpertOnly,
    /// Master difficulty only.
    MasterOnly,
    /// Hardmode worlds only.
    HardmodeOnly,
    /// Pre-Hardmode worlds only.
    PreHardmodeOnly,
    /// Nighttime only (`!is_day`).
    NightOnly,
    /// Blood Moon only.
    BloodMoonOnly,
    /// Any of the given biome flag bits is active.
    BiomeMask(u32),
    /// All of the given boss bits must be set.
    DownedBossMask(u32),
    /// Every nested condition must match.
    All(Vec<DropCondition>),
}

impl DropCondition {
    /// Evaluate this condition against a context.
    pub fn matches(&self, ctx: &DropContext) -> bool {
        match self {
            Self::Always => true,
            Self::ClassicOnly => matches!(
                ctx.difficulty,
                DifficultyMode::Classic | DifficultyMode::Journey
            ),
            Self::ExpertOnly => matches!(
                ctx.difficulty,
                DifficultyMode::Expert | DifficultyMode::Master
            ),
            Self::MasterOnly => ctx.difficulty == DifficultyMode::Master,
            Self::HardmodeOnly => ctx.hardmode,
            Self::PreHardmodeOnly => !ctx.hardmode,
            Self::NightOnly => !ctx.is_day,
            Self::BloodMoonOnly => ctx.is_blood_moon,
            Self::BiomeMask(mask) => *mask == 0 || (ctx.biome_flags & *mask) != 0,
            Self::DownedBossMask(mask) => *mask == 0 || (ctx.downed_bosses & *mask) == *mask,
            Self::All(conditions) => conditions.iter().all(|c| c.matches(ctx)),
        }
    }
}

/// A weighted option for [`DropRule::OneFromOptions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropOption {
    /// Item produced when this option is selected.
    pub item_id: ItemId,
    /// Minimum count.
    pub min_count: u16,
    /// Maximum count.
    pub max_count: u16,
    /// Selection weight.
    pub weight: u32,
}

impl DropOption {
    /// Construct a weighted drop option.
    pub const fn new(item_id: ItemId, min_count: u16, max_count: u16, weight: u32) -> Self {
        Self {
            item_id,
            min_count,
            max_count,
            weight,
        }
    }

    /// Construct a weighted drop option with a fixed count.
    pub const fn fixed(item_id: ItemId, count: u16, weight: u32) -> Self {
        Self::new(item_id, count, count, weight)
    }
}

/// Composable loot rule tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropRule {
    /// Independent chance roll with a count range.
    Common {
        /// Item dropped on success.
        item_id: ItemId,
        /// Chance numerator.
        chance_num: u32,
        /// Chance denominator.
        chance_den: u32,
        /// Minimum drop count.
        min_count: u16,
        /// Maximum drop count.
        max_count: u16,
    },
    /// Select exactly one weighted option.
    OneFromOptions(Vec<DropOption>),
    /// Evaluate the inner rule only when the condition matches.
    Conditional {
        /// Guard condition.
        condition: DropCondition,
        /// Rule evaluated when the condition matches.
        rule: Box<DropRule>,
    },
    /// Evaluate child rules in order.
    Sequential(Vec<DropRule>),
    /// Evaluate all child rules.
    AllOf(Vec<DropRule>),
    /// Roll a copper amount and auto-split into Platinum/Gold/Silver/Copper.
    Coins {
        /// Minimum copper value (inclusive).
        copper_min: u32,
        /// Maximum copper value (inclusive).
        copper_max: u32,
    },
    /// In Expert/Master drop the treasure bag item; in Classic/Journey roll
    /// the classic rules instead.
    BossBag {
        /// Treasure Bag item dropped in Expert/Master.
        bag_item_id: ItemId,
        /// Classic/Journey fallback rules.
        classic_rules: Box<DropRule>,
    },
}

impl DropRule {
    /// Construct a [`DropRule::Common`].
    pub fn common(
        item_id: ItemId,
        chance_num: u32,
        chance_den: u32,
        min_count: u16,
        max_count: u16,
    ) -> Self {
        Self::Common {
            item_id,
            chance_num,
            chance_den,
            min_count,
            max_count,
        }
    }

    /// Construct a guaranteed roll with a variable count.
    pub fn always(item_id: ItemId, min_count: u16, max_count: u16) -> Self {
        Self::common(item_id, 1, 1, min_count, max_count)
    }

    /// Construct a guaranteed roll with a fixed count.
    pub fn fixed(item_id: ItemId, count: u16) -> Self {
        Self::common(item_id, 1, 1, count, count)
    }

    /// Construct a [`DropRule::OneFromOptions`].
    pub fn one_from_options(options: Vec<DropOption>) -> Self {
        Self::OneFromOptions(options)
    }

    /// Construct a [`DropRule::Conditional`].
    pub fn conditional(condition: DropCondition, rule: DropRule) -> Self {
        Self::Conditional {
            condition,
            rule: Box::new(rule),
        }
    }

    /// Construct a [`DropRule::Sequential`].
    pub fn sequential(rules: Vec<DropRule>) -> Self {
        Self::Sequential(rules)
    }

    /// Construct a [`DropRule::AllOf`].
    pub fn all_of(rules: Vec<DropRule>) -> Self {
        Self::AllOf(rules)
    }

    /// Construct a [`DropRule::Coins`].
    pub fn coins(copper_min: u32, copper_max: u32) -> Self {
        Self::Coins {
            copper_min,
            copper_max,
        }
    }

    /// Construct a [`DropRule::BossBag`].
    pub fn boss_bag(bag_item_id: ItemId, classic_rules: DropRule) -> Self {
        Self::BossBag {
            bag_item_id,
            classic_rules: Box::new(classic_rules),
        }
    }

    /// Roll this rule, appending any produced stacks to `out`.
    pub fn roll(&self, ctx: &DropContext, rng: &mut LootRng, out: &mut Vec<ItemStack>) {
        match self {
            Self::Common {
                item_id,
                chance_num,
                chance_den,
                min_count,
                max_count,
            } => {
                if roll_chance_with_luck(rng, *chance_num, *chance_den, ctx.player_luck) {
                    let count = roll_count(*min_count, *max_count, rng);
                    if count > 0 {
                        out.push(ItemStack::new(*item_id, count, DEFAULT_MAX_STACK));
                    }
                }
            }
            Self::OneFromOptions(options) => {
                roll_options(options, rng, out);
            }
            Self::Conditional { condition, rule } => {
                if condition.matches(ctx) {
                    rule.roll(ctx, rng, out);
                }
            }
            Self::Sequential(rules) | Self::AllOf(rules) => {
                for rule in rules {
                    rule.roll(ctx, rng, out);
                }
            }
            Self::Coins {
                copper_min,
                copper_max,
            } => {
                let lo = u64::from((*copper_min).min(*copper_max));
                let hi = u64::from((*copper_min).max(*copper_max));
                let amount = if lo == hi {
                    lo
                } else {
                    lo + rng.gen_range_u64(hi - lo + 1)
                };
                out.extend(split_coins(amount));
            }
            Self::BossBag {
                bag_item_id,
                classic_rules,
            } => {
                if ctx.is_expert_or_master() {
                    out.push(ItemStack::new(*bag_item_id, 1, DEFAULT_MAX_STACK));
                } else {
                    classic_rules.roll(ctx, rng, out);
                }
            }
        }
    }

    /// Roll this rule into a fresh vector.
    pub fn generate(&self, ctx: &DropContext, rng: &mut LootRng) -> Vec<ItemStack> {
        let mut out = Vec::new();
        self.roll(ctx, rng, &mut out);
        out
    }
}

fn roll_count(min_count: u16, max_count: u16, rng: &mut LootRng) -> u16 {
    let lo = u64::from(min_count.min(max_count));
    let hi = u64::from(min_count.max(max_count));
    if hi <= lo {
        return lo as u16;
    }
    (lo + rng.gen_range_u64(hi - lo + 1)) as u16
}

fn roll_options(options: &[DropOption], rng: &mut LootRng, out: &mut Vec<ItemStack>) {
    let total: u64 = options.iter().map(|option| u64::from(option.weight)).sum();
    if total == 0 {
        return;
    }
    let mut pick = rng.gen_range_u64(total);
    let mut chosen: Option<DropOption> = None;
    for option in options {
        let weight = u64::from(option.weight);
        if pick < weight {
            chosen = Some(*option);
            break;
        }
        pick -= weight;
    }
    if let Some(option) = chosen {
        let count = roll_count(option.min_count, option.max_count, rng);
        if count > 0 {
            out.push(ItemStack::new(option.item_id, count, DEFAULT_MAX_STACK));
        }
    }
}

fn push_coin_denom(out: &mut Vec<ItemStack>, item_id: ItemId, count: u64) {
    let mut remaining = count;
    while remaining > 0 {
        let chunk = remaining.min(u64::from(COIN_MAX_STACK)) as u16;
        out.push(ItemStack::new(item_id, chunk, COIN_MAX_STACK));
        remaining -= u64::from(chunk);
    }
}

/// Split a copper amount into Platinum (74), Gold (73), Silver (72), and
/// Copper (71) stacks. Denominations are emitted from highest to lowest and
/// only nonzero denominations are included.
pub fn split_coins(copper_total: u64) -> Vec<ItemStack> {
    let mut out = Vec::new();
    let mut remaining = copper_total;

    let platinum = remaining / COPPER_PER_PLATINUM;
    remaining %= COPPER_PER_PLATINUM;
    let gold = remaining / COPPER_PER_GOLD;
    remaining %= COPPER_PER_GOLD;
    let silver = remaining / COPPER_PER_SILVER;
    remaining %= COPPER_PER_SILVER;
    let copper = remaining;

    if platinum > 0 {
        push_coin_denom(&mut out, ITEM_PLATINUM_COIN, platinum);
    }
    if gold > 0 {
        push_coin_denom(&mut out, ITEM_GOLD_COIN, gold);
    }
    if silver > 0 {
        push_coin_denom(&mut out, ITEM_SILVER_COIN, silver);
    }
    if copper > 0 {
        push_coin_denom(&mut out, ITEM_COPPER_COIN, copper);
    }
    out
}

// ---------------------------------------------------------------------------
// Vanilla loot database
// ---------------------------------------------------------------------------

/// Regular enemy loot entry.
#[derive(Clone, Debug)]
pub struct EnemyLoot {
    /// Enemy NPC ID.
    pub npc_id: NpcId,
    /// Human-readable vanilla name.
    pub name: &'static str,
    /// Rules evaluated when this enemy is killed.
    pub rules: Vec<DropRule>,
}

/// Boss loot entry.
#[derive(Clone, Debug)]
pub struct BossLoot {
    /// Boss NPC ID.
    pub npc_id: NpcId,
    /// Human-readable vanilla name.
    pub name: &'static str,
    /// Direct Classic-mode drops.
    pub classic_rules: Vec<DropRule>,
    /// Treasure Bag item dropped in Expert/Master.
    pub bag_item_id: ItemId,
    /// Master-mode Relic item.
    pub relic_item_id: ItemId,
    /// Contents rolled by `open_treasure_bag`.
    pub bag_rules: Vec<DropRule>,
}

/// Vanilla loot database for Terraria 1.4.6.2.
#[derive(Clone, Debug)]
pub struct LootDatabase {
    /// Regular enemy entries.
    pub enemies: Vec<EnemyLoot>,
    /// Boss entries.
    pub bosses: Vec<BossLoot>,
}

impl LootDatabase {
    /// Build the vanilla 1.4.6.2 loot database.
    pub fn vanilla_1_4_6() -> Self {
        Self {
            enemies: vanilla_enemies(),
            bosses: vanilla_bosses(),
        }
    }

    /// Look up a regular enemy by NPC ID.
    pub fn enemy_by_npc(&self, npc_id: NpcId) -> Option<&EnemyLoot> {
        self.enemies.iter().find(|entry| entry.npc_id == npc_id)
    }

    /// Look up a regular enemy by name.
    pub fn enemy_by_name(&self, name: &str) -> Option<&EnemyLoot> {
        self.enemies.iter().find(|entry| entry.name == name)
    }

    /// Look up a boss by NPC ID.
    pub fn boss_by_npc(&self, npc_id: NpcId) -> Option<&BossLoot> {
        self.bosses.iter().find(|entry| entry.npc_id == npc_id)
    }

    /// Look up a boss by name.
    pub fn boss_by_name(&self, name: &str) -> Option<&BossLoot> {
        self.bosses.iter().find(|entry| entry.name == name)
    }

    /// Look up a boss by its Treasure Bag item ID.
    pub fn boss_by_bag(&self, bag_item: ItemId) -> Option<&BossLoot> {
        self.bosses
            .iter()
            .find(|entry| entry.bag_item_id == bag_item)
    }

    /// Roll and return drops for an enemy by NPC ID.
    pub fn roll_enemy(
        &self,
        npc_id: NpcId,
        ctx: &DropContext,
        rng: &mut LootRng,
    ) -> Vec<ItemStack> {
        let Some(entry) = self.enemy_by_npc(npc_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for rule in &entry.rules {
            rule.roll(ctx, rng, &mut out);
        }
        out
    }

    /// Roll and return drops for an enemy by name.
    pub fn roll_enemy_by_name(
        &self,
        name: &str,
        ctx: &DropContext,
        rng: &mut LootRng,
    ) -> Vec<ItemStack> {
        let Some(entry) = self.enemy_by_name(name) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for rule in &entry.rules {
            rule.roll(ctx, rng, &mut out);
        }
        out
    }

    /// Roll and return drops for a boss by NPC ID.
    ///
    /// Classic/Journey worlds roll the boss's classic rules. Expert worlds drop
    /// the Treasure Bag; Master worlds drop both the Treasure Bag and the Relic.
    pub fn roll_boss(&self, npc_id: NpcId, ctx: &DropContext, rng: &mut LootRng) -> Vec<ItemStack> {
        let Some(entry) = self.boss_by_npc(npc_id) else {
            return Vec::new();
        };
        roll_boss_entry(entry, ctx, rng)
    }

    /// Roll and return drops for a boss by name.
    pub fn roll_boss_by_name(
        &self,
        name: &str,
        ctx: &DropContext,
        rng: &mut LootRng,
    ) -> Vec<ItemStack> {
        let Some(entry) = self.boss_by_name(name) else {
            return Vec::new();
        };
        roll_boss_entry(entry, ctx, rng)
    }

    /// Open a Treasure Bag item and return its contents.
    pub fn open_treasure_bag(
        &self,
        bag_item: ItemId,
        ctx: &DropContext,
        rng: &mut LootRng,
    ) -> Vec<ItemStack> {
        let Some(entry) = self.boss_by_bag(bag_item) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for rule in &entry.bag_rules {
            rule.roll(ctx, rng, &mut out);
        }
        out
    }

    /// Open a crate using this database's vanilla tables.
    pub fn open_crate(&self, kind: CrateKind, rng: &mut LootRng) -> Vec<ItemStack> {
        open_crate(kind, rng)
    }

    /// Roll a pot using this database's vanilla tables.
    pub fn roll_pot(&self, rng: &mut LootRng) -> Vec<ItemStack> {
        roll_pot(rng)
    }

    /// Roll a Shadow Orb / Crimson Heart break.
    pub fn roll_orb_or_heart(
        &self,
        is_crimson: bool,
        count_broken: u32,
        rng: &mut LootRng,
    ) -> Vec<ItemStack> {
        roll_orb_or_heart(is_crimson, count_broken, rng)
    }

    /// Roll one Extractinator payout.
    pub fn roll_extractinator(&self, rng: &mut LootRng) -> Vec<ItemStack> {
        roll_extractinator(rng)
    }
}

fn roll_boss_entry(entry: &BossLoot, ctx: &DropContext, rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    match ctx.difficulty {
        DifficultyMode::Classic | DifficultyMode::Journey => {
            for rule in &entry.classic_rules {
                rule.roll(ctx, rng, &mut out);
            }
        }
        DifficultyMode::Expert | DifficultyMode::Master => {
            out.push(ItemStack::new(entry.bag_item_id, 1, DEFAULT_MAX_STACK));
            if ctx.difficulty == DifficultyMode::Master {
                out.push(ItemStack::new(entry.relic_item_id, 1, DEFAULT_MAX_STACK));
            }
        }
    }
    out
}

fn vanilla_enemies() -> Vec<EnemyLoot> {
    vec![
        EnemyLoot {
            npc_id: NPC_BLUE_SLIME,
            name: "Blue Slime",
            rules: vec![
                DropRule::always(ITEM_GEL, 1, 2),
                DropRule::Conditional {
                    condition: DropCondition::ClassicOnly,
                    rule: Box::new(DropRule::common(ITEM_SLIME_STAFF, 1, 10_000, 1, 1)),
                },
                DropRule::Conditional {
                    condition: DropCondition::ExpertOnly,
                    rule: Box::new(DropRule::common(ITEM_SLIME_STAFF, 1, 800, 1, 1)),
                },
                DropRule::coins(5, 25),
            ],
        },
        EnemyLoot {
            npc_id: NPC_ZOMBIE,
            name: "Zombie",
            rules: vec![
                DropRule::common(ITEM_SHACKLE, 1, 100, 1, 1),
                DropRule::common(ITEM_ZOMBIE_ARM, 1, 250, 1, 1),
                DropRule::coins(10, 50),
            ],
        },
        EnemyLoot {
            npc_id: NPC_DEMON_EYE,
            name: "Demon Eye",
            rules: vec![
                DropRule::common(ITEM_LENS, 1, 3, 1, 1),
                DropRule::coins(10, 50),
            ],
        },
        EnemyLoot {
            npc_id: NPC_SKELETON,
            name: "Skeleton",
            rules: vec![
                DropRule::common(ITEM_BONE, 1, 2, 1, 2),
                DropRule::coins(20, 90),
            ],
        },
        EnemyLoot {
            npc_id: NPC_EATER_OF_SOULS,
            name: "Eater of Souls",
            rules: vec![
                DropRule::common(ITEM_ROTTEN_CHUNK, 1, 3, 1, 1),
                DropRule::coins(20, 80),
            ],
        },
        EnemyLoot {
            npc_id: npc_id(173),
            name: "Crimera",
            rules: vec![
                DropRule::common(ITEM_VERTEBRA, 1, 3, 1, 1),
                DropRule::coins(20, 80),
            ],
        },
        EnemyLoot {
            npc_id: NPC_HARPY,
            name: "Harpy",
            rules: vec![
                DropRule::common(ITEM_FEATHER, 1, 2, 1, 2),
                DropRule::coins(30, 120),
            ],
        },
        EnemyLoot {
            npc_id: NPC_MIMIC,
            name: "Mimic",
            rules: vec![
                DropRule::common(ITEM_DUAL_HOOK, 1, 100, 1, 1),
                DropRule::coins(2_000, 10_000),
            ],
        },
        EnemyLoot {
            npc_id: NPC_CHAOS_ELEMENTAL,
            name: "Chaos Elemental",
            rules: vec![
                DropRule::Conditional {
                    condition: DropCondition::ClassicOnly,
                    rule: Box::new(DropRule::common(ITEM_ROD_OF_DISCORD, 1, 500, 1, 1)),
                },
                DropRule::Conditional {
                    condition: DropCondition::ExpertOnly,
                    rule: Box::new(DropRule::common(ITEM_ROD_OF_DISCORD, 1, 400, 1, 1)),
                },
                DropRule::coins(50, 200),
            ],
        },
    ]
}

fn boss_entry(
    npc: NpcId,
    name: &'static str,
    bag_raw: u16,
    relic_raw: u16,
    classic_rules: Vec<DropRule>,
    bag_rules: Vec<DropRule>,
) -> BossLoot {
    BossLoot {
        npc_id: npc,
        name,
        classic_rules,
        bag_item_id: item_id(bag_raw),
        relic_item_id: item_id(relic_raw),
        bag_rules,
    }
}

fn vanilla_bosses() -> Vec<BossLoot> {
    let emblems = |rng_weight: u32| {
        vec![
            DropOption::fixed(ITEM_WARRIOR_EMBLEM, 1, rng_weight),
            DropOption::fixed(ITEM_RANGER_EMBLEM, 1, rng_weight),
            DropOption::fixed(ITEM_SORCERER_EMBLEM, 1, rng_weight),
            DropOption::fixed(ITEM_SUMMONER_EMBLEM, 1, rng_weight),
        ]
    };

    vec![
        boss_entry(
            NPC_KING_SLIME,
            "King Slime",
            3318,
            4923,
            vec![
                DropRule::always(ITEM_GEL, 1, 3),
                DropRule::common(ITEM_SLIME_STAFF, 1, 100, 1, 1),
                DropRule::coins(500, 1_500),
            ],
            vec![
                DropRule::fixed(ITEM_ROYAL_GEL, 1),
                DropRule::fixed(ITEM_SLIMY_SADDLE, 1),
                DropRule::always(ITEM_GEL, 2, 5),
                DropRule::coins(1_000, 3_000),
            ],
        ),
        boss_entry(
            NPC_EYE_OF_CTHULHU,
            "Eye of Cthulhu",
            3319,
            4924,
            vec![
                DropRule::always(ITEM_DEMONITE_ORE, 30, 90),
                DropRule::coins(1_000, 2_500),
            ],
            vec![
                DropRule::fixed(ITEM_SHIELD_OF_CTHULHU, 1),
                DropRule::always(ITEM_DEMONITE_ORE, 30, 90),
                DropRule::coins(2_000, 5_000),
            ],
        ),
        boss_entry(
            NPC_EATER_OF_WORLDS,
            "Eater of Worlds",
            3320,
            4925,
            vec![
                DropRule::always(ITEM_DEMONITE_ORE, 20, 60),
                DropRule::always(ITEM_SHADOW_SCALE, 10, 30),
                DropRule::coins(2_000, 5_000),
            ],
            vec![
                DropRule::fixed(ITEM_WORM_SCARF, 1),
                DropRule::always(ITEM_DEMONITE_ORE, 40, 90),
                DropRule::always(ITEM_SHADOW_SCALE, 20, 45),
                DropRule::coins(3_000, 8_000),
            ],
        ),
        boss_entry(
            NPC_BRAIN_OF_CTHULHU,
            "Brain of Cthulhu",
            3321,
            4926,
            vec![
                DropRule::always(ITEM_CRIMITANE_ORE, 20, 60),
                DropRule::always(ITEM_TISSUE_SAMPLE, 10, 30),
                DropRule::coins(2_000, 5_000),
            ],
            vec![
                DropRule::fixed(ITEM_BRAIN_OF_CONFUSION, 1),
                DropRule::always(ITEM_CRIMITANE_ORE, 40, 90),
                DropRule::always(ITEM_TISSUE_SAMPLE, 20, 45),
                DropRule::coins(3_000, 8_000),
            ],
        ),
        boss_entry(
            NPC_QUEEN_BEE,
            "Queen Bee",
            3322,
            4927,
            vec![
                DropRule::always(ITEM_BEE_WAX, 5, 15),
                DropRule::common(ITEM_HONEY_COMB, 1, 4, 1, 1),
                DropRule::coins(1_500, 4_000),
            ],
            vec![
                DropRule::fixed(ITEM_HIVE_PACK, 1),
                DropRule::always(ITEM_BEE_WAX, 10, 20),
                DropRule::coins(2_000, 6_000),
            ],
        ),
        boss_entry(
            NPC_SKELETRON,
            "Skeletron",
            3323,
            4928,
            vec![
                DropRule::always(ITEM_BONE, 10, 30),
                DropRule::common(ITEM_BOOK_OF_SKULLS, 1, 7, 1, 1),
                DropRule::coins(2_000, 5_000),
            ],
            vec![
                DropRule::fixed(ITEM_BONE_GLOVE, 1),
                DropRule::always(ITEM_BONE, 20, 40),
                DropRule::common(ITEM_SKELETRON_HAND, 1, 3, 1, 1),
                DropRule::coins(3_000, 8_000),
            ],
        ),
        boss_entry(
            NPC_WALL_OF_FLESH,
            "Wall of Flesh",
            3324,
            4929,
            vec![
                DropRule::fixed(ITEM_PWNHAMMER, 1),
                DropRule::OneFromOptions(emblems(1)),
                DropRule::coins(3_000, 8_000),
            ],
            vec![
                DropRule::fixed(ITEM_DEMON_HEART, 1),
                DropRule::fixed(ITEM_PWNHAMMER, 1),
                DropRule::OneFromOptions(emblems(1)),
                DropRule::coins(5_000, 12_000),
            ],
        ),
        boss_entry(
            NPC_THE_DESTROYER,
            "The Destroyer",
            3325,
            4930,
            vec![
                DropRule::always(ITEM_HALLOWED_BAR, 15, 30),
                DropRule::always(ITEM_SOUL_OF_MIGHT, 20, 40),
                DropRule::coins(5_000, 12_000),
            ],
            vec![
                DropRule::fixed(ITEM_MECHANICAL_BATTERY_PIECE, 1),
                DropRule::always(ITEM_HALLOWED_BAR, 25, 45),
                DropRule::always(ITEM_SOUL_OF_MIGHT, 30, 60),
                DropRule::coins(8_000, 16_000),
            ],
        ),
        boss_entry(
            NPC_THE_TWINS,
            "The Twins",
            3326,
            4931,
            vec![
                DropRule::always(ITEM_HALLOWED_BAR, 15, 30),
                DropRule::always(ITEM_SOUL_OF_SIGHT, 20, 40),
                DropRule::coins(5_000, 12_000),
            ],
            vec![
                DropRule::fixed(ITEM_MECHANICAL_WHEEL_PIECE, 1),
                DropRule::always(ITEM_HALLOWED_BAR, 25, 45),
                DropRule::always(ITEM_SOUL_OF_SIGHT, 30, 60),
                DropRule::coins(8_000, 16_000),
            ],
        ),
        boss_entry(
            NPC_SKELETRON_PRIME,
            "Skeletron Prime",
            3327,
            4932,
            vec![
                DropRule::always(ITEM_HALLOWED_BAR, 15, 30),
                DropRule::always(ITEM_SOUL_OF_FRIGHT, 20, 40),
                DropRule::coins(5_000, 12_000),
            ],
            vec![
                DropRule::fixed(ITEM_MECHANICAL_SKULL_PIECE, 1),
                DropRule::always(ITEM_HALLOWED_BAR, 25, 45),
                DropRule::always(ITEM_SOUL_OF_FRIGHT, 30, 60),
                DropRule::coins(8_000, 16_000),
            ],
        ),
        boss_entry(
            NPC_PLANTERA,
            "Plantera",
            3328,
            4933,
            vec![
                DropRule::fixed(ITEM_TEMPLE_KEY, 1),
                DropRule::coins(6_000, 15_000),
            ],
            vec![
                DropRule::fixed(ITEM_SPORE_SAC, 1),
                DropRule::fixed(ITEM_TEMPLE_KEY, 1),
                DropRule::coins(10_000, 20_000),
            ],
        ),
        boss_entry(
            NPC_GOLEM,
            "Golem",
            3329,
            4934,
            vec![
                DropRule::always(ITEM_BEETLE_HUSK, 4, 8),
                DropRule::common(ITEM_PICKSAW, 1, 4, 1, 1),
                DropRule::coins(8_000, 18_000),
            ],
            vec![
                DropRule::fixed(ITEM_SHINY_STONE, 1),
                DropRule::always(ITEM_BEETLE_HUSK, 8, 15),
                DropRule::fixed(ITEM_PICKSAW, 1),
                DropRule::coins(12_000, 25_000),
            ],
        ),
        boss_entry(
            NPC_DUKE_FISHRON,
            "Duke Fishron",
            3330,
            4935,
            vec![
                DropRule::common(ITEM_FLAIRON, 1, 5, 1, 1),
                DropRule::coins(10_000, 25_000),
            ],
            vec![
                DropRule::fixed(ITEM_SHRIMPY_TRUFFLE, 1),
                DropRule::fixed(ITEM_FLAIRON, 1),
                DropRule::coins(15_000, 30_000),
            ],
        ),
        boss_entry(
            NPC_LUNATIC_CULTIST,
            "Lunatic Cultist",
            3331,
            4936,
            vec![
                DropRule::fixed(ITEM_ANCIENT_MANIPULATOR, 1),
                DropRule::coins(10_000, 25_000),
            ],
            vec![
                DropRule::fixed(ITEM_ANCIENT_MANIPULATOR, 1),
                DropRule::coins(15_000, 30_000),
            ],
        ),
        boss_entry(
            NPC_MOON_LORD,
            "Moon Lord",
            3332,
            4937,
            vec![
                DropRule::always(ITEM_LUMINITE, 30, 60),
                DropRule::OneFromOptions(vec![
                    DropOption::fixed(ITEM_MEOWMERE, 1, 1),
                    DropOption::fixed(ITEM_SDMG, 1, 1),
                    DropOption::fixed(ITEM_PORTAL_GUN, 1, 1),
                ]),
                DropRule::coins(20_000, 50_000),
            ],
            vec![
                DropRule::fixed(ITEM_PORTAL_GUN, 1),
                DropRule::always(ITEM_LUMINITE, 40, 80),
                DropRule::OneFromOptions(vec![
                    DropOption::fixed(ITEM_MEOWMERE, 1, 1),
                    DropOption::fixed(ITEM_SDMG, 1, 1),
                ]),
                DropRule::coins(30_000, 60_000),
            ],
        ),
        boss_entry(
            NPC_QUEEN_SLIME,
            "Queen Slime",
            4955,
            4938,
            vec![
                DropRule::always(ITEM_GEL, 20, 50),
                DropRule::coins(8_000, 18_000),
            ],
            vec![
                DropRule::fixed(ITEM_VOLATILE_GELATIN, 1),
                DropRule::fixed(ITEM_GELATINOUS_PILLION, 1),
                DropRule::coins(12_000, 25_000),
            ],
        ),
        boss_entry(
            NPC_EMPRESS_OF_LIGHT,
            "Empress of Light",
            4956,
            4939,
            vec![
                DropRule::common(ITEM_TERRAPRISMA, 1, 20, 1, 1),
                DropRule::coins(12_000, 28_000),
            ],
            vec![
                DropRule::fixed(ITEM_SOARING_INSIGNIA, 1),
                DropRule::coins(18_000, 35_000),
            ],
        ),
        boss_entry(
            NPC_DEERCLOPS,
            "Deerclops",
            5113,
            4940,
            vec![
                DropRule::common(ITEM_EYEBRELLA, 1, 3, 1, 1),
                DropRule::coins(5_000, 12_000),
            ],
            vec![
                DropRule::fixed(ITEM_EYEBRELLA, 1),
                DropRule::fixed(ITEM_LUCY_THE_AXE, 1),
                DropRule::coins(8_000, 16_000),
            ],
        ),
    ]
}

// ---------------------------------------------------------------------------
// Free-function vanilla loot helpers
// ---------------------------------------------------------------------------

/// Open a boss Treasure Bag item using the vanilla 1.4.6.2 contents table.
pub fn open_treasure_bag(bag_item: ItemId, ctx: &DropContext, rng: &mut LootRng) -> Vec<ItemStack> {
    let db = LootDatabase::vanilla_1_4_6();
    db.open_treasure_bag(bag_item, ctx, rng)
}

/// Crate variants available from crates in vanilla 1.4.6.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CrateKind {
    /// Wooden Crate.
    Wooden,
    /// Iron Crate.
    Iron,
    /// Golden Crate.
    Golden,
    /// Biome-specific pre-Hardmode crate.
    Biome(BiomeCrate),
    /// Biome-specific Hardmode crate.
    Hardmode(HardmodeCrate),
}

/// Biome-specific crate variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BiomeCrate {
    /// Boreal Crate.
    Boreal,
    /// Frozen Crate.
    Frozen,
    /// Jungle Crate.
    Jungle,
    /// Sky Crate.
    Sky,
    /// Desert Crate.
    Desert,
    /// Ocean Crate.
    Ocean,
    /// Corrupt Crate.
    Corruption,
    /// Crimson Crate.
    Crimson,
    /// Hallowed Crate.
    Hallow,
    /// Dungeon Crate.
    Dungeon,
}

/// Hardmode biome crate variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HardmodeCrate {
    /// Boreal Crate.
    Boreal,
    /// Frozen Crate.
    Frozen,
    /// Jungle Crate.
    Jungle,
    /// Hallowed Crate.
    Hallow,
    /// Corrupt Crate.
    Corruption,
    /// Crimson Crate.
    Crimson,
    /// Dungeon Crate.
    Dungeon,
}

impl From<BiomeCrate> for CrateKind {
    fn from(value: BiomeCrate) -> Self {
        Self::Biome(value)
    }
}

impl From<HardmodeCrate> for CrateKind {
    fn from(value: HardmodeCrate) -> Self {
        Self::Hardmode(value)
    }
}

const COMMON_CRATE_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_IRON_ORE, 4, 10, 20),
    DropOption::new(ITEM_COPPER_ORE, 4, 10, 20),
    DropOption::new(ITEM_SILVER_ORE, 3, 8, 14),
    DropOption::new(ITEM_GOLD_ORE, 3, 8, 12),
    DropOption::new(ITEM_IRON_BAR, 2, 5, 12),
    DropOption::new(ITEM_COPPER_BAR, 2, 5, 12),
    DropOption::new(ITEM_TORCH, 4, 12, 10),
];

const WOODEN_CRATE_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_WOOD, 8, 20, 24),
    DropOption::new(ITEM_STONE_BLOCK, 8, 20, 18),
    DropOption::new(ITEM_ACORN, 1, 4, 16),
    DropOption::new(ITEM_GEL, 2, 6, 14),
    DropOption::new(ITEM_TORCH, 3, 10, 14),
    DropOption::new(ITEM_IRON_ORE, 2, 6, 8),
    DropOption::new(ITEM_COPPER_ORE, 2, 6, 6),
];

const IRON_CRATE_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_IRON_ORE, 6, 14, 22),
    DropOption::new(ITEM_COPPER_ORE, 6, 14, 18),
    DropOption::new(ITEM_SILVER_ORE, 4, 10, 16),
    DropOption::new(ITEM_GOLD_ORE, 4, 10, 14),
    DropOption::new(ITEM_IRON_BAR, 3, 8, 14),
    DropOption::new(ITEM_COPPER_BAR, 3, 8, 12),
    DropOption::new(ITEM_STONE_BLOCK, 10, 20, 4),
];

const GOLDEN_CRATE_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_GOLD_ORE, 8, 18, 22),
    DropOption::new(ITEM_GOLD_BAR, 5, 12, 20),
    DropOption::new(ITEM_SILVER_ORE, 8, 18, 16),
    DropOption::new(ITEM_SILVER_BAR, 5, 12, 14),
    DropOption::new(ITEM_IRON_ORE, 6, 14, 10),
    DropOption::new(ITEM_COPPER_ORE, 6, 14, 8),
    DropOption::new(ITEM_LESSER_HEALING_POTION, 2, 5, 10),
];

const HARDMODE_CRATE_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_COBALT_ORE, 10, 20, 20),
    DropOption::new(ITEM_MYTHRIL_ORE, 8, 16, 18),
    DropOption::new(ITEM_ADAMANTITE_ORE, 5, 12, 14),
    DropOption::new(ITEM_TITANIUM_ORE, 5, 12, 14),
    DropOption::new(ITEM_HALLOWED_BAR, 3, 8, 14),
    DropOption::new(ITEM_SOUL_OF_LIGHT, 2, 6, 10),
    DropOption::new(ITEM_SOUL_OF_NIGHT, 2, 6, 10),
];

const POT_OPTIONS: &[DropOption] = &[
    DropOption::fixed(ITEM_TORCH, 1, 18),
    DropOption::fixed(ITEM_LESSER_HEALING_POTION, 1, 16),
    DropOption::fixed(ITEM_MANA_POTION, 1, 14),
    DropOption::fixed(ITEM_GLOWSTICK, 1, 12),
    DropOption::fixed(ITEM_ROPE, 1, 10),
    DropOption::fixed(ITEM_BOMB, 1, 10),
    DropOption::fixed(ITEM_ACORN, 1, 8),
    DropOption::new(ITEM_COPPER_COIN, 5, 40, 12),
];

const SHADOW_ORB_OPTIONS: &[DropOption] = &[
    DropOption::fixed(ITEM_BALL_O_HURT, 1, 20),
    DropOption::fixed(ITEM_BAND_OF_REGENERATION, 1, 20),
    DropOption::fixed(ITEM_MAGIC_MISSILE, 1, 18),
    DropOption::fixed(ITEM_VILETHORN, 1, 18),
    DropOption::fixed(ITEM_STARFURY, 1, 16),
    DropOption::fixed(ITEM_SHADOW_ORB, 1, 8),
];

const CRIMSON_ORB_OPTIONS: &[DropOption] = &[
    DropOption::fixed(ITEM_THE_MEATBALL, 1, 20),
    DropOption::fixed(ITEM_BAND_OF_REGENERATION, 1, 20),
    DropOption::fixed(ITEM_MAGIC_MISSILE, 1, 18),
    DropOption::fixed(ITEM_CRIMSON_ROD, 1, 18),
    DropOption::fixed(ITEM_STARFURY, 1, 16),
    DropOption::fixed(ITEM_SHADOW_ORB, 1, 8),
];

const EXTRACTINATOR_OPTIONS: &[DropOption] = &[
    DropOption::new(ITEM_COPPER_COIN, 1, 60, 18),
    DropOption::new(ITEM_IRON_ORE, 1, 5, 12),
    DropOption::new(ITEM_COPPER_ORE, 1, 5, 12),
    DropOption::new(ITEM_SILVER_ORE, 1, 4, 10),
    DropOption::new(ITEM_GOLD_ORE, 1, 3, 8),
    DropOption::fixed(ITEM_AMETHYST, 1, 6),
    DropOption::fixed(ITEM_TOPAZ, 1, 5),
    DropOption::fixed(ITEM_SAPPHIRE, 1, 4),
    DropOption::fixed(ITEM_EMERALD, 1, 4),
    DropOption::fixed(ITEM_RUBY, 1, 3),
    DropOption::fixed(ITEM_DIAMOND, 1, 2),
];

/// Open a crate of the given kind and return its contents.
pub fn open_crate(kind: CrateKind, rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    match kind {
        CrateKind::Wooden => {
            out.push(ItemStack::new(
                ITEM_WOOD,
                roll_count(8, 18, rng),
                DEFAULT_MAX_STACK,
            ));
            roll_options(WOODEN_CRATE_OPTIONS, rng, &mut out);
            roll_options(COMMON_CRATE_OPTIONS, rng, &mut out);
            DropRule::coins(20, 120).roll(&DropContext::default(), rng, &mut out);
        }
        CrateKind::Iron => {
            out.push(ItemStack::new(ITEM_IRON_BAR, 2, DEFAULT_MAX_STACK));
            roll_options(IRON_CRATE_OPTIONS, rng, &mut out);
            roll_options(COMMON_CRATE_OPTIONS, rng, &mut out);
            DropRule::coins(60, 260).roll(&DropContext::default(), rng, &mut out);
        }
        CrateKind::Golden => {
            out.push(ItemStack::new(ITEM_GOLD_BAR, 2, DEFAULT_MAX_STACK));
            roll_options(GOLDEN_CRATE_OPTIONS, rng, &mut out);
            roll_options(GOLDEN_CRATE_OPTIONS, rng, &mut out);
            DropRule::coins(200, 800).roll(&DropContext::default(), rng, &mut out);
        }
        CrateKind::Biome(biome) => {
            let (thematic, count) = match biome {
                BiomeCrate::Boreal => (ITEM_BOREAL_WOOD, 10),
                BiomeCrate::Frozen => (ITEM_ICE_BLOCK, 10),
                BiomeCrate::Jungle => (ITEM_RICH_MAHOGANY, 10),
                BiomeCrate::Sky => (ITEM_FEATHER, 3),
                BiomeCrate::Desert => (ITEM_SAND_BLOCK, 12),
                BiomeCrate::Ocean => (ITEM_CORAL, 3),
                BiomeCrate::Corruption => (ITEM_DEMONITE_ORE, 8),
                BiomeCrate::Crimson => (ITEM_CRIMITANE_ORE, 8),
                BiomeCrate::Hallow => (ITEM_CRYSTAL_SHARD, 6),
                BiomeCrate::Dungeon => (ITEM_BONE, 8),
            };
            out.push(ItemStack::new(thematic, count, DEFAULT_MAX_STACK));
            roll_options(COMMON_CRATE_OPTIONS, rng, &mut out);
            DropRule::coins(40, 180).roll(&DropContext::default(), rng, &mut out);
        }
        CrateKind::Hardmode(hardmode) => {
            let thematic = match hardmode {
                HardmodeCrate::Boreal => ITEM_COBALT_ORE,
                HardmodeCrate::Frozen => ITEM_ADAMANTITE_ORE,
                HardmodeCrate::Jungle => ITEM_MYTHRIL_ORE,
                HardmodeCrate::Hallow => ITEM_HALLOWED_BAR,
                HardmodeCrate::Corruption => ITEM_SOUL_OF_NIGHT,
                HardmodeCrate::Crimson => ITEM_TITANIUM_ORE,
                HardmodeCrate::Dungeon => ITEM_ECTOPLASM,
            };
            out.push(ItemStack::new(thematic, 4, DEFAULT_MAX_STACK));
            roll_options(HARDMODE_CRATE_OPTIONS, rng, &mut out);
            roll_options(HARDMODE_CRATE_OPTIONS, rng, &mut out);
            DropRule::coins(150, 600).roll(&DropContext::default(), rng, &mut out);
        }
    }
    out
}

/// Roll a Shadow Orb or Crimson Heart break.
///
/// The first break (`count_broken == 0`) guarantees a Musket in Corruption
/// worlds or an Undertaker in Crimson worlds. Every break also produces one
/// weighted orb reward from the appropriate world-evil table.
pub fn roll_orb_or_heart(is_crimson: bool, count_broken: u32, rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    if count_broken == 0 {
        let weapon = if is_crimson {
            ITEM_UNDERTAKER
        } else {
            ITEM_MUSKET
        };
        out.push(ItemStack::new(weapon, 1, DEFAULT_MAX_STACK));
    }
    let options = if is_crimson {
        CRIMSON_ORB_OPTIONS
    } else {
        SHADOW_ORB_OPTIONS
    };
    roll_options(options, rng, &mut out);
    out
}

/// Roll the contents of a broken pot.
pub fn roll_pot(rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    let copper = 5 + rng.gen_range_u32(146);
    out.extend(split_coins(u64::from(copper)));
    roll_options(POT_OPTIONS, rng, &mut out);
    out
}

/// Roll one Extractinator payout.
pub fn roll_extractinator(rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    roll_options(EXTRACTINATOR_OPTIONS, rng, &mut out);
    if out.is_empty() {
        out.push(ItemStack::new(ITEM_COPPER_COIN, 1, COIN_MAX_STACK));
    }
    out
}

/// Roll `blocks` independent Extractinator payouts.
pub fn roll_extractinator_batch(blocks: u32, rng: &mut LootRng) -> Vec<ItemStack> {
    let mut out = Vec::new();
    for _ in 0..blocks {
        out.extend(roll_extractinator(rng));
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn total_copper(stacks: &[ItemStack]) -> u64 {
        stacks.iter().fold(0u64, |sum, stack| {
            let value = match stack.item_id {
                ITEM_COPPER_COIN => 1,
                ITEM_SILVER_COIN => 100,
                ITEM_GOLD_COIN => 10_000,
                ITEM_PLATINUM_COIN => 1_000_000,
                _ => 0,
            };
            sum + value * u64::from(stack.stack)
        })
    }

    #[test]
    fn coins_split_into_denominations() {
        let stacks = split_coins(0);
        assert!(stacks.is_empty());

        let stacks = split_coins(99);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].item_id, ITEM_COPPER_COIN);
        assert_eq!(stacks[0].stack, 99);

        let stacks = split_coins(12_345);
        assert_eq!(stacks.len(), 3);
        assert_eq!((stacks[0].item_id, stacks[0].stack), (ITEM_GOLD_COIN, 1));
        assert_eq!((stacks[1].item_id, stacks[1].stack), (ITEM_SILVER_COIN, 23));
        assert_eq!((stacks[2].item_id, stacks[2].stack), (ITEM_COPPER_COIN, 45));
        assert_eq!(total_copper(&stacks), 12_345);

        let stacks = split_coins(1_234_567);
        assert_eq!(stacks.len(), 4);
        assert_eq!(
            (stacks[0].item_id, stacks[0].stack),
            (ITEM_PLATINUM_COIN, 1)
        );
        assert_eq!((stacks[1].item_id, stacks[1].stack), (ITEM_GOLD_COIN, 23));
        assert_eq!((stacks[2].item_id, stacks[2].stack), (ITEM_SILVER_COIN, 45));
        assert_eq!((stacks[3].item_id, stacks[3].stack), (ITEM_COPPER_COIN, 67));
        assert_eq!(total_copper(&stacks), 1_234_567);
    }

    #[test]
    fn coin_rule_uses_requested_range() {
        let mut rng = LootRng::new(7);
        let rule = DropRule::coins(101, 101);
        let drops = rule.generate(&DropContext::default(), &mut rng);
        assert_eq!(total_copper(&drops), 101);
        assert_eq!(drops.len(), 2);
        assert_eq!((drops[0].item_id, drops[0].stack), (ITEM_SILVER_COIN, 1));
        assert_eq!((drops[1].item_id, drops[1].stack), (ITEM_COPPER_COIN, 1));
    }

    #[test]
    fn luck_aggregation_and_clamping() {
        let neutral = PlayerLuck::new();
        assert_eq!(neutral.total(), 0.0);

        let stacked = PlayerLuck::new()
            .with_torch_luck(5.0)
            .with_garden_gnome(true)
            .with_ladybug(true)
            .with_luck_potion(LuckPotion::Greater)
            .with_coin_luck(0.2)
            .with_galaxy_pearl(true)
            .with_lantern_night(true);
        assert!((stacked.total() - LUCK_MAX).abs() < f32::EPSILON);

        let vanilla_max = stacked.with_torch_luck(0.2);
        assert!((vanilla_max.total() - 1.43).abs() < 1e-5);

        let negative = PlayerLuck::new().with_torch_luck(-5.0).with_coin_luck(-5.0);
        assert!((negative.total() - LUCK_MIN).abs() < f32::EPSILON);

        let partial = PlayerLuck::new()
            .with_garden_gnome(true)
            .with_ladybug(true)
            .with_luck_potion(LuckPotion::Lesser)
            .with_coin_luck(1.0)
            .with_galaxy_pearl(true)
            .with_lantern_night(true);
        // 0 + 0.2 + 0.2 + 0.1 + 0.2 + 0.03 + 0.3 = 1.03
        assert!((partial.total() - 1.03).abs() < 1e-5);
    }

    #[test]
    fn luck_empirically_shifts_rare_drops() {
        let trials = 60_000u32;
        let mut positive_rng = LootRng::new(0xDEAD_BEEF);
        let mut negative_rng = LootRng::new(0xDEAD_BEEF);
        let mut positive_hits = 0u32;
        let mut negative_hits = 0u32;
        for _ in 0..trials {
            if roll_chance_with_luck(&mut positive_rng, 1, 500, 1.0) {
                positive_hits += 1;
            }
            if roll_chance_with_luck(&mut negative_rng, 1, 500, -0.7) {
                negative_hits += 1;
            }
        }
        // Positive luck doubles the chance (1/250); negative luck reduces it
        // to 0.3x (1/1667). Expect roughly 240 vs 36 hits.
        assert!(positive_hits > 150, "positive hits: {positive_hits}");
        assert!(negative_hits < 90, "negative hits: {negative_hits}");
        assert!(
            positive_hits > negative_hits * 2,
            "positive={positive_hits}, negative={negative_hits}"
        );
    }

    #[test]
    fn drop_conditions_compose() {
        let ctx = DropContext {
            difficulty: DifficultyMode::Expert,
            hardmode: true,
            player_luck: 0.0,
            biome_flags: BIOME_SNOW | BIOME_UNDERGROUND,
            is_day: false,
            is_blood_moon: true,
            is_eclipse: false,
            downed_bosses: DOWNED_KING_SLIME | DOWNED_WALL_OF_FLESH,
            player_count: 2,
        };
        assert!(DropCondition::Always.matches(&ctx));
        assert!(!DropCondition::ClassicOnly.matches(&ctx));
        assert!(DropCondition::ExpertOnly.matches(&ctx));
        assert!(!DropCondition::MasterOnly.matches(&ctx));
        assert!(DropCondition::HardmodeOnly.matches(&ctx));
        assert!(!DropCondition::PreHardmodeOnly.matches(&ctx));
        assert!(DropCondition::NightOnly.matches(&ctx));
        assert!(DropCondition::BloodMoonOnly.matches(&ctx));
        assert!(DropCondition::BiomeMask(BIOME_SNOW).matches(&ctx));
        assert!(!DropCondition::BiomeMask(BIOME_JUNGLE).matches(&ctx));
        assert!(
            DropCondition::DownedBossMask(DOWNED_KING_SLIME | DOWNED_WALL_OF_FLESH).matches(&ctx)
        );
        assert!(!DropCondition::DownedBossMask(DOWNED_MOON_LORD).matches(&ctx));
        assert!(
            DropCondition::All(vec![
                DropCondition::ExpertOnly,
                DropCondition::HardmodeOnly,
                DropCondition::BloodMoonOnly,
            ])
            .matches(&ctx)
        );

        let mut rng = LootRng::new(9);
        let rule = DropRule::conditional(DropCondition::MasterOnly, DropRule::fixed(ITEM_GEL, 1));
        assert!(rule.generate(&ctx, &mut rng).is_empty());
    }

    #[test]
    fn boss_drops_differ_by_difficulty() {
        let db = LootDatabase::vanilla_1_4_6();
        assert!(db.enemies.len() >= 9);
        assert!(db.bosses.len() >= 15);
        assert!(db.boss_by_name("King Slime").is_some());
        assert!(db.boss_by_name("Moon Lord").is_some());

        let king = db.boss_by_name("King Slime").unwrap();
        let classic = DropContext::new(DifficultyMode::Classic);
        let expert = DropContext::new(DifficultyMode::Expert);
        let master = DropContext::new(DifficultyMode::Master);

        let mut rng = LootRng::new(123);
        let classic_drops = db.roll_boss(king.npc_id, &classic, &mut rng);
        assert!(!classic_drops.is_empty());
        assert!(classic_drops.iter().all(|s| s.item_id != king.bag_item_id));
        assert!(
            classic_drops
                .iter()
                .all(|s| s.item_id != king.relic_item_id)
        );

        let mut rng = LootRng::new(123);
        let expert_drops = db.roll_boss(king.npc_id, &expert, &mut rng);
        assert_eq!(expert_drops.len(), 1);
        assert_eq!(expert_drops[0].item_id, king.bag_item_id);
        assert_eq!(expert_drops[0].stack, 1);

        let mut rng = LootRng::new(123);
        let master_drops = db.roll_boss(king.npc_id, &master, &mut rng);
        assert_eq!(master_drops.len(), 2);
        assert_eq!(master_drops[0].item_id, king.bag_item_id);
        assert_eq!(master_drops[1].item_id, king.relic_item_id);

        // Every boss has a distinct bag and relic.
        let mut bags = Vec::new();
        let mut relics = Vec::new();
        for boss in &db.bosses {
            assert!(
                !bags.contains(&boss.bag_item_id),
                "duplicate bag for {}",
                boss.name
            );
            assert!(
                !relics.contains(&boss.relic_item_id),
                "duplicate relic for {}",
                boss.name
            );
            bags.push(boss.bag_item_id);
            relics.push(boss.relic_item_id);
        }
    }

    #[test]
    fn treasure_bag_opening_and_boss_bag_rule() {
        let db = LootDatabase::vanilla_1_4_6();
        let king = db.boss_by_name("King Slime").unwrap();
        let expert = DropContext::new(DifficultyMode::Expert);

        let mut rng_a = LootRng::new(55);
        let a = open_treasure_bag(king.bag_item_id, &expert, &mut rng_a);
        assert!(!a.is_empty());
        assert!(a.iter().any(|s| s.item_id == ITEM_ROYAL_GEL));
        assert!(total_copper(&a) >= 1_000);

        let mut rng_b = LootRng::new(55);
        let b = db.open_treasure_bag(king.bag_item_id, &expert, &mut rng_b);
        assert_eq!(a, b);

        let mut rng = LootRng::new(1);
        let unknown = open_treasure_bag(item_id(1), &expert, &mut rng);
        assert!(unknown.is_empty());

        let rule = DropRule::boss_bag(king.bag_item_id, DropRule::fixed(ITEM_GEL, 2));
        let classic = DropContext::new(DifficultyMode::Classic);
        let classic_out = rule.generate(&classic, &mut LootRng::new(2));
        assert_eq!(classic_out.len(), 1);
        assert_eq!(classic_out[0].item_id, ITEM_GEL);
        let expert_out = rule.generate(&expert, &mut LootRng::new(2));
        assert_eq!(expert_out.len(), 1);
        assert_eq!(expert_out[0].item_id, king.bag_item_id);
    }

    #[test]
    fn chaos_elemental_rod_of_discord_rates() {
        let db = LootDatabase::vanilla_1_4_6();
        let chaos = db.enemy_by_npc(NPC_CHAOS_ELEMENTAL).unwrap();
        let classic_ctx = DropContext::new(DifficultyMode::Classic);
        let expert_ctx = DropContext::new(DifficultyMode::Expert);

        // Classic rate is 1/500, expert rate is 1/400. Check both rules exist.
        let has_classic = chaos.rules.iter().any(|rule| {
            matches!(
                rule,
                DropRule::Conditional {
                    condition: DropCondition::ClassicOnly,
                    rule,
                } if matches!(
                    rule.as_ref(),
                    DropRule::Common {
                        item_id,
                        chance_num: 1,
                        chance_den: 500,
                        ..
                    } if *item_id == ITEM_ROD_OF_DISCORD
                )
            )
        });
        let has_expert = chaos.rules.iter().any(|rule| {
            matches!(
                rule,
                DropRule::Conditional {
                    condition: DropCondition::ExpertOnly,
                    rule,
                } if matches!(
                    rule.as_ref(),
                    DropRule::Common {
                        item_id,
                        chance_num: 1,
                        chance_den: 400,
                        ..
                    } if *item_id == ITEM_ROD_OF_DISCORD
                )
            )
        });
        assert!(has_classic);
        assert!(has_expert);

        let rule = DropRule::common(ITEM_ROD_OF_DISCORD, 1, 1, 1, 1);
        let mut rng = LootRng::new(3);
        let drops = rule.generate(&classic_ctx, &mut rng);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].item_id, ITEM_ROD_OF_DISCORD);

        let mut rng = LootRng::new(3);
        let drops = rule.generate(&expert_ctx, &mut rng);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].item_id, ITEM_ROD_OF_DISCORD);
    }

    #[test]
    fn first_orb_guarantees_world_evil_weapon() {
        let mut rng1 = LootRng::new(101);
        let corruption_first = roll_orb_or_heart(false, 0, &mut rng1);
        assert_eq!(corruption_first[0].item_id, ITEM_MUSKET);
        assert_eq!(corruption_first[0].stack, 1);

        let mut rng2 = LootRng::new(101);
        let crimson_first = roll_orb_or_heart(true, 0, &mut rng2);
        assert_eq!(crimson_first[0].item_id, ITEM_UNDERTAKER);
        assert_eq!(crimson_first[0].stack, 1);

        let mut rng3 = LootRng::new(101);
        let later_orb = roll_orb_or_heart(false, 1, &mut rng3);
        assert!(!later_orb.is_empty());
        assert!(later_orb.iter().all(|s| s.item_id != ITEM_MUSKET));

        let mut rng4 = LootRng::new(101);
        let later_heart = roll_orb_or_heart(true, 2, &mut rng4);
        assert!(!later_heart.is_empty());
        assert!(later_heart.iter().all(|s| s.item_id != ITEM_UNDERTAKER));
    }

    #[test]
    fn crates_pots_and_extractinator_are_deterministic() {
        let crate_kinds = [
            CrateKind::Wooden,
            CrateKind::Iron,
            CrateKind::Golden,
            CrateKind::Biome(BiomeCrate::Frozen),
            CrateKind::Biome(BiomeCrate::Corruption),
            CrateKind::Hardmode(HardmodeCrate::Hallow),
            CrateKind::Hardmode(HardmodeCrate::Jungle),
        ];
        for kind in crate_kinds {
            let mut a = LootRng::new(777);
            let first = open_crate(kind, &mut a);
            assert!(!first.is_empty(), "empty crate for {kind:?}");
            assert!(first.iter().all(|s| s.stack > 0));

            let mut b = LootRng::new(777);
            let second = open_crate(kind, &mut b);
            assert_eq!(first, second);
        }

        let mut a = LootRng::new(888);
        let pot_a = roll_pot(&mut a);
        assert!(!pot_a.is_empty());
        assert!(total_copper(&pot_a) > 0);
        let mut b = LootRng::new(888);
        let pot_b = roll_pot(&mut b);
        assert_eq!(pot_a, pot_b);

        let mut a = LootRng::new(999);
        let ext_a = roll_extractinator(&mut a);
        assert!(!ext_a.is_empty());
        assert!(ext_a.iter().all(|s| s.stack > 0));
        let mut b = LootRng::new(999);
        let ext_b = roll_extractinator(&mut b);
        assert_eq!(ext_a, ext_b);

        let mut batch_rng = LootRng::new(999);
        let batch = roll_extractinator_batch(12, &mut batch_rng);
        assert!(batch.len() >= 12);
    }

    #[test]
    fn rng_methods_and_seed_determinism() {
        let mut rng = LootRng::new(42);
        let mut clone = LootRng::from_seed(42);
        assert_eq!(rng.state(), clone.state());
        assert_eq!(rng.next_u64(), clone.next_u64());
        assert_eq!(rng.next_u64(), clone.next_u64());

        let f = LootRng::new(1).next_f32();
        assert!((0.0..1.0).contains(&f));

        let mut a = LootRng::new(1234);
        let mut b = LootRng::new(1234);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        for _ in 0..100 {
            assert_eq!(a.gen_range_u16(10), b.gen_range_u16(10));
            assert_eq!(a.gen_range_u32(10), b.gen_range_u32(10));
            assert_eq!(a.gen_range_u64(10), b.gen_range_u64(10));
        }
        for _ in 0..1000 {
            assert!(LootRng::new(5).gen_range_u32(7) < 7);
        }
        assert_eq!(LootRng::new(5).gen_range_u32(1), 0);
        assert_eq!(LootRng::new(5).gen_range_u16(0), 0);
        assert_eq!(LootRng::new(5).gen_range_u64(0), 0);

        // Different seeds produce different streams.
        let mut c = LootRng::new(1);
        let mut d = LootRng::new(2);
        assert_ne!(c.next_u64(), d.next_u64());
    }

    #[test]
    fn rule_composition_evaluates_in_order() {
        let ctx = DropContext::default();
        let rule = DropRule::sequential(vec![
            DropRule::fixed(ITEM_GEL, 2),
            DropRule::all_of(vec![
                DropRule::fixed(ITEM_WOOD, 3),
                DropRule::OneFromOptions(vec![
                    DropOption::fixed(ITEM_TORCH, 1, 100),
                    DropOption::fixed(ITEM_ROPE, 1, 100),
                ]),
            ]),
        ]);
        let drops = rule.generate(&ctx, &mut LootRng::new(17));
        assert_eq!(drops.len(), 3);
        assert_eq!(drops[0].item_id, ITEM_GEL);
        assert_eq!(drops[1].item_id, ITEM_WOOD);
        assert!(drops[2].item_id == ITEM_TORCH || drops[2].item_id == ITEM_ROPE);
    }
}
