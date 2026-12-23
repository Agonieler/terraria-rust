//! Vanilla item use styles, consumables, accessories, and armor set bonuses.
//!
//! All item and buff identifiers in this module are verified against Terraria
//! v1.4.6.2 (release 329). The module is deterministic and headless: callers
//! pass equipment, vitals, buffs, permanent-upgrade progress, and environment
//! flags explicitly.

use crate::combat::{BuffSet, Vitals};
use tr_core::{BuffId, ItemId};

// ---------------------------------------------------------------------------
// Item IDs (Terraria v1.4.6.2, release 329)
// ---------------------------------------------------------------------------

// Boots
const HERMES_BOOTS: u16 = 54;
const FLURRY_BOOTS: u16 = 320;
const SAILFISH_BOOTS: u16 = 3201;
const DUNERIDER_BOOTS: u16 = 4055;
const SPECTRE_BOOTS: u16 = 405;
const LIGHTNING_BOOTS: u16 = 898;
const FROSTSPARK_BOOTS: u16 = 1861;
const TERRASPARK_BOOTS: u16 = 5000;

// Jumps and balloons
const CLOUD_IN_A_BOTTLE: u16 = 53;
const BLIZZARD_IN_A_BOTTLE: u16 = 987;
const SANDSTORM_IN_A_BOTTLE: u16 = 857;
const FART_IN_A_JAR: u16 = 1724;
const TSUNAMI_IN_A_BOTTLE: u16 = 3200;
const SHINY_RED_BALLOON: u16 = 159;
const BUNDLE_OF_BALLOONS: u16 = 1164;

// Shields, mobility, and defense
const SHIELD_OF_CTHULHU: u16 = 3097;
const COBALT_SHIELD: u16 = 156;
const OBSIDIAN_SHIELD: u16 = 397;
const ANKH_SHIELD: u16 = 1613;
const MASTER_NINJA_GEAR: u16 = 984;
const WORM_SCARF: u16 = 3224;
const BRAIN_OF_CONFUSION: u16 = 3223;
const CELESTIAL_SHELL: u16 = 3110;

// Emblems and utility
const WARRIOR_EMBLEM: u16 = 490;
const RANGER_EMBLEM: u16 = 491;
const SORCERER_EMBLEM: u16 = 489;
const SUMMONER_EMBLEM: u16 = 2998;
const MANA_FLOWER: u16 = 555;
const PHILOSOPHERS_STONE: u16 = 535;
const CHARM_OF_MYTHS: u16 = 860;

// Healing and mana potions
const LESSER_HEALING_POTION: u16 = 28;
const HEALING_POTION: u16 = 188;
const GREATER_HEALING_POTION: u16 = 499;
const SUPER_HEALING_POTION: u16 = 3544;
const LESSER_MANA_POTION: u16 = 110;
const MANA_POTION: u16 = 189;
const GREATER_MANA_POTION: u16 = 500;
const SUPER_MANA_POTION: u16 = 2209;

// Permanent upgrades
const LIFE_CRYSTAL: u16 = 29;
const LIFE_FRUIT: u16 = 1291;
const MANA_CRYSTAL: u16 = 109;
const DEMON_HEART: u16 = 3335;
const ARTISAN_LOAF: u16 = 5326;
const VITAL_CRYSTAL: u16 = 5337;
const AEGIS_FRUIT: u16 = 5338;
const ARCANE_CRYSTAL: u16 = 5339;
const AMBROSIA: u16 = 5340;
const GALAXY_PEARL: u16 = 5336;

// Buff potions
const IRONSKIN_POTION: u16 = 292;
const SWIFTNESS_POTION: u16 = 290;
const REGENERATION_POTION: u16 = 289;
const ENDURANCE_POTION: u16 = 2346;
const WRATH_POTION: u16 = 2349;
const RAGE_POTION: u16 = 2347;
const LIFEFORCE_POTION: u16 = 2345;
const FEATHERFALL_POTION: u16 = 295;
const GRAVITATION_POTION: u16 = 305;
const SPELUNKER_POTION: u16 = 296;
const SHINE_POTION: u16 = 298;
const NIGHT_OWL_POTION: u16 = 299;
const WATER_WALKING_POTION: u16 = 302;
const OBSIDIAN_SKIN_POTION: u16 = 288;

// Boss summon items
const SLIME_CROWN: u16 = 560;
const SUSPICIOUS_LOOKING_EYE: u16 = 43;
const WORM_FOOD: u16 = 70;
const BLOODY_SPINE: u16 = 1331;
const ABEEMINATION: u16 = 1133;
const MECHANICAL_EYE: u16 = 544;
const MECHANICAL_WORM: u16 = 556;
const MECHANICAL_SKULL: u16 = 557;
const LIHZAHRD_CELL: u16 = 1293;
const CELESTIAL_SIGIL: u16 = 3601;

// Armor pieces
const WOOD_HELMET: u16 = 727;
const WOOD_BREASTPLATE: u16 = 728;
const WOOD_GREAVES: u16 = 729;

const SHADOW_HELMET: u16 = 102;
const SHADOW_SCALEMAIL: u16 = 101;
const SHADOW_GREAVES: u16 = 100;

const CRIMSON_HELMET: u16 = 792;
const CRIMSON_SCALEMAIL: u16 = 793;
const CRIMSON_GREAVES: u16 = 794;

const JUNGLE_HAT: u16 = 228;
const JUNGLE_SHIRT: u16 = 229;
const JUNGLE_PANTS: u16 = 230;

const METEOR_HELMET: u16 = 123;
const METEOR_SUIT: u16 = 124;
const METEOR_LEGGINGS: u16 = 125;

const NECRO_HELMET: u16 = 151;
const NECRO_BREASTPLATE: u16 = 152;
const NECRO_GREAVES: u16 = 153;

const MOLTEN_HELMET: u16 = 231;
const MOLTEN_BREASTPLATE: u16 = 232;
const MOLTEN_GREAVES: u16 = 233;

const HALLOWED_MASK: u16 = 559;
const HALLOWED_HELMET: u16 = 553;
const HALLOWED_HEADGEAR: u16 = 558;
const HALLOWED_HOOD: u16 = 4873;
const HALLOWED_PLATE_MAIL: u16 = 551;
const HALLOWED_GREAVES: u16 = 552;

const CHLOROPHYTE_MASK: u16 = 1001;
const CHLOROPHYTE_HELMET: u16 = 1002;
const CHLOROPHYTE_HEADGEAR: u16 = 1003;
const CHLOROPHYTE_PLATE_MAIL: u16 = 1004;
const CHLOROPHYTE_GREAVES: u16 = 1005;

const SPECTRE_MASK: u16 = 1503;
const SPECTRE_HOOD: u16 = 2189;
const SPECTRE_ROBE: u16 = 1504;
const SPECTRE_PANTS: u16 = 1505;

const SHROOMITE_HEADGEAR: u16 = 1546;
const SHROOMITE_MASK: u16 = 1547;
const SHROOMITE_HELMET: u16 = 1548;
const SHROOMITE_PLATE_MAIL: u16 = 1549;
const SHROOMITE_GREAVES: u16 = 1550;

const BEETLE_HELMET: u16 = 2199;
const BEETLE_SCALE_MAIL: u16 = 2200;
const BEETLE_SHELL: u16 = 2201;
const BEETLE_LEGGINGS: u16 = 2202;

const SOLAR_FLARE_HELMET: u16 = 2763;
const SOLAR_FLARE_BREASTPLATE: u16 = 2764;
const SOLAR_FLARE_LEGGINGS: u16 = 2765;

const VORTEX_HELMET: u16 = 2757;
const VORTEX_BREASTPLATE: u16 = 2758;
const VORTEX_LEGGINGS: u16 = 2759;

const NEBULA_HELMET: u16 = 2760;
const NEBULA_BREASTPLATE: u16 = 2761;
const NEBULA_LEGGINGS: u16 = 2762;

const STARDUST_HELMET: u16 = 3381;
const STARDUST_PLATE: u16 = 3382;
const STARDUST_LEGGINGS: u16 = 3383;

// ---------------------------------------------------------------------------
// Buff IDs (Terraria v1.4.6.2, release 329)
// ---------------------------------------------------------------------------

const POTION_SICKNESS_RAW: u16 = 21;
const MANA_SICKNESS_RAW: u16 = 94;

const OBSIDIAN_SKIN_BUFF_RAW: u16 = 1;
const REGENERATION_BUFF_RAW: u16 = 2;
const SWIFTNESS_BUFF_RAW: u16 = 3;
const IRONSKIN_BUFF_RAW: u16 = 5;
const FEATHERFALL_BUFF_RAW: u16 = 8;
const SPELUNKER_BUFF_RAW: u16 = 9;
const SHINE_BUFF_RAW: u16 = 11;
const NIGHT_OWL_BUFF_RAW: u16 = 12;
const WATER_WALKING_BUFF_RAW: u16 = 15;
const GRAVITATION_BUFF_RAW: u16 = 18;
const LIFEFORCE_BUFF_RAW: u16 = 113;
const ENDURANCE_BUFF_RAW: u16 = 114;
const RAGE_BUFF_RAW: u16 = 115;
const WRATH_BUFF_RAW: u16 = 117;

// ---------------------------------------------------------------------------
// Timing constants
// ---------------------------------------------------------------------------

/// Duration of one Terraria second in simulation ticks.
pub const TICKS_PER_SECOND: u32 = 60;

/// Healing-potion sickness duration without a cooldown reduction (60 seconds).
pub const POTION_SICKNESS_TICKS: u32 = 60 * TICKS_PER_SECOND;
/// Reduced healing-potion sickness duration with Philosopher's Stone or Charm
/// of Myths (45 seconds, a 25% reduction).
pub const REDUCED_POTION_SICKNESS_TICKS: u32 = 45 * TICKS_PER_SECOND;
/// Mana-potion sickness duration (60 seconds).
pub const MANA_SICKNESS_TICKS: u32 = 60 * TICKS_PER_SECOND;

/// Duration of standard 4-minute stat buff potions.
pub const STAT_BUFF_TICKS: u32 = 4 * 60 * TICKS_PER_SECOND;
/// Duration of 5-minute utility buff potions.
pub const UTILITY_BUFF_TICKS: u32 = 5 * 60 * TICKS_PER_SECOND;
/// Duration of a Gravitation Potion buff (3 minutes).
pub const GRAVITATION_BUFF_TICKS: u32 = 3 * 60 * TICKS_PER_SECOND;

/// Flight time granted by Spectre/Lightning/Frostspark/Terraspark boots
/// (0.7 seconds).
pub const BOOTS_FLIGHT_TICKS: u32 = 42;
/// Lava immunity granted by Terraspark Boots (7 seconds).
pub const TERRASPARK_LAVA_IMMUNITY_TICKS: u32 = 7 * TICKS_PER_SECOND;

/// Extra jumps granted by a single double-jump bottle.
pub const SINGLE_BOTTLE_EXTRA_JUMPS: u8 = 1;
/// Extra jumps granted by the Bundle of Balloons.
pub const BUNDLE_BALLOONS_EXTRA_JUMPS: u8 = 3;
/// Jump-height bonus from a Shiny Red Balloon, in percent.
pub const RED_BALLOON_JUMP_BONUS_PERCENT: i32 = 30;
/// Jump-height bonus from a Bundle of Balloons, in percent.
pub const BUNDLE_BALLOONS_JUMP_BONUS_PERCENT: i32 = 60;

/// Max life crystals that can be consumed (100 -> 400 life).
pub const LIFE_CRYSTALS_MAX: u32 = 15;
/// Max life fruits that can be consumed (400 -> 500 life).
pub const LIFE_FRUITS_MAX: u32 = 20;
/// Max mana crystals that can be consumed (20 -> 200 mana).
pub const MANA_CRYSTALS_MAX: u32 = 9;

/// Life gained per Life Crystal.
pub const LIFE_CRYSTAL_BONUS: i32 = 20;
/// Life gained per Life Fruit.
pub const LIFE_FRUIT_BONUS: i32 = 5;
/// Mana gained per Mana Crystal.
pub const MANA_CRYSTAL_BONUS: i32 = 20;

/// Maximum life before Life Fruit (base 100 + 15 * 20).
pub const LIFE_CRYSTAL_CAP: i32 = 400;
/// Absolute maximum life (base 100 + 15 * 20 + 20 * 5).
pub const LIFE_CAP: i32 = 500;
/// Absolute maximum mana (base 20 + 9 * 20).
pub const MANA_CAP: i32 = 200;

// ---------------------------------------------------------------------------
// Equipment evaluation
// ---------------------------------------------------------------------------

/// The dash ability granted by equipped armor or accessories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DashKind {
    /// No dash ability.
    #[default]
    None,
    /// Shield of Cthulhu dash.
    ShieldOfCthulhu,
    /// Master Ninja Gear (Tabi) dash.
    MasterNinjaGear,
    /// Solar Flare armor dash.
    SolarFlare,
}

/// Full armor-set bonuses recognized by this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmorSetBonus {
    /// Wood set: +1 defense.
    Wood,
    /// Shadow set: melee speed and movement speed.
    Shadow,
    /// Crimson set: all-class damage and critical chance.
    Crimson,
    /// Jungle set: magic damage, critical chance, and mana efficiency.
    Jungle,
    /// Meteor set: magic damage and free Space Gun mana cost.
    Meteor,
    /// Necro set: ranged critical chance and ammo conservation.
    Necro,
    /// Molten set: melee damage.
    Molten,
    /// Hallowed set: Holy Protection.
    Hallowed,
    /// Chlorophyte set: Leaf Crystal.
    Chlorophyte,
    /// Spectre set: magic bonuses (mask) or lifesteal (hood).
    Spectre,
    /// Shroomite set: ranged bonuses and stationary stealth.
    Shroomite,
    /// Beetle set: Beetle Might (scale mail) or Endurance (shell).
    Beetle,
    /// Solar Flare set: Solar Blaze, damage reduction, and solar dash.
    Solar,
    /// Vortex set: ranged bonuses and Vortex Stealth.
    Vortex,
    /// Nebula set: magic bonuses and Nebula buffs.
    Nebula,
    /// Stardust set: summon bonuses, minion slots, and Stardust Guardian.
    Stardust,
}

/// Aggregated equipment statistics derived from the three armor slots and any
/// number of accessory slots.
///
/// Multipliers start at `1.0`; critical bonuses are percentage points added to
/// the player's base critical chance. `armor` is ordered as
/// `[head, body, legs]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerEquipStats {
    /// Total defense contributed by armor and accessories.
    pub defense: i32,
    /// Bonus maximum life from permanent upgrades applied to these stats.
    pub max_life_bonus: i32,
    /// Bonus maximum mana from permanent upgrades applied to these stats.
    pub max_mana_bonus: i32,
    /// Melee damage multiplier.
    pub melee_damage_multiplier: f32,
    /// Ranged damage multiplier.
    pub ranged_damage_multiplier: f32,
    /// Magic damage multiplier.
    pub magic_damage_multiplier: f32,
    /// Summon damage multiplier.
    pub summon_damage_multiplier: f32,
    /// Bonus melee critical chance in percentage points.
    pub melee_crit_bonus: i32,
    /// Bonus ranged critical chance in percentage points.
    pub ranged_crit_bonus: i32,
    /// Bonus magic critical chance in percentage points.
    pub magic_crit_bonus: i32,
    /// Bonus summon critical chance in percentage points.
    pub summon_crit_bonus: i32,
    /// Bonus melee attack speed in percent.
    pub melee_speed_bonus_percent: i32,
    /// Movement speed multiplier.
    pub movement_speed_multiplier: f32,
    /// Jump height bonus in percent.
    pub jump_height_bonus_percent: i32,
    /// Number of extra jumps (double, triple, ... jumps) granted.
    pub extra_jumps: u8,
    /// Whether any running-speed boots are equipped.
    pub speed_boots: bool,
    /// Whether short rocket-boot flight is available.
    pub flight: bool,
    /// Rocket-boot flight duration in ticks.
    pub flight_ticks: u32,
    /// Whether the player can walk on water.
    pub water_walking: bool,
    /// Whether ice skates prevent slippery ice movement.
    pub ice_skates: bool,
    /// Whether lava immunity is available.
    pub lava_immunity: bool,
    /// Remaining lava immunity duration in ticks.
    pub lava_immunity_ticks: u32,
    /// Whether knockback is negated.
    pub knockback_immune: bool,
    /// Whether fire blocks can be touched safely.
    pub fire_block_immune: bool,
    /// Whether most debuffs are negated (Ankh Shield).
    pub debuff_immune: bool,
    /// Whether the player can breathe underwater.
    pub water_breathing: bool,
    /// Whether the Celestial Shell's werewolf form is active.
    pub werewolf: bool,
    /// Whether wall sliding/climbing is available.
    pub wall_slide: bool,
    /// Best available dash ability.
    pub dash: DashKind,
    /// Total dodge chance in percent.
    pub dodge_chance_percent: i32,
    /// Total unconditional damage reduction in percent.
    pub damage_reduction_percent: i32,
    /// Whether taking damage confuses nearby enemies (Brain of Confusion).
    pub confusion_on_damage: bool,
    /// Mana cost multiplier (1.0 is normal; Mana Flower/Jungle reduce it).
    pub mana_cost_multiplier: f32,
    /// Whether Mana Flower auto-consumes mana potions.
    pub auto_use_mana_potions: bool,
    /// Additional natural life regeneration points per second.
    pub life_regen_bonus: i32,
    /// Additional natural mana regeneration points per second.
    pub mana_regen_bonus: i32,
    /// Healing-potion cooldown multiplier (0.75 with Philosopher's Stone or
    /// Charm of Myths).
    pub potion_cooldown_multiplier: f32,
    /// Healing-potion cooldown reduction in percent.
    pub potion_sickness_reduction_percent: i32,
    /// Whether Philosopher's Stone is equipped.
    pub has_philosophers_stone: bool,
    /// Whether Charm of Myths is equipped.
    pub has_charm_of_myths: bool,
    /// Bonus minion slots.
    pub minion_slots_bonus: i32,
    /// Bonus sentry slots.
    pub sentry_slots_bonus: i32,
    /// Chance in percent to conserve ranged ammunition.
    pub ammo_save_chance_percent: i32,
    /// Mining speed bonus in percent.
    pub mining_speed_bonus_percent: i32,
    /// Luck bonus added by permanent upgrades.
    pub luck_bonus: f32,
    /// The active full armor set bonus, if any.
    pub armor_set_bonus: Option<ArmorSetBonus>,
    /// Meteor set: Space Gun costs no mana.
    pub meteor_space_gun_free: bool,
    /// Hallowed set: Holy Protection dodge is available.
    pub holy_protection: bool,
    /// Chlorophyte set: Leaf Crystal minion is active.
    pub chlorophyte_leaf_crystal: bool,
    /// Spectre set with hood: magic damage heals the player.
    pub spectre_lifesteal: bool,
    /// Beetle set with shell: defensive Beetle Endurance.
    pub beetle_shell: bool,
    /// Beetle Scale Mail set: maximum Beetle Might bonus in percent.
    pub beetle_might_percent: i32,
    /// Beetle Shell set: maximum Beetle Endurance damage reduction in percent.
    pub beetle_endurance_percent: i32,
    /// Shroomite set: stationary stealth bonus is available.
    pub shroomite_stealth: bool,
    /// Vortex set: stationary stealth bonus is available.
    pub vortex_stealth: bool,
    /// Nebula set: Nebula buffs are available.
    pub nebula_buffs: bool,
    /// Solar Flare set: Solar Blaze is active.
    pub solar_blaze: bool,
    /// Stardust set: Stardust Guardian is active.
    pub stardust_guardian: bool,
}

impl Default for PlayerEquipStats {
    fn default() -> Self {
        Self {
            defense: 0,
            max_life_bonus: 0,
            max_mana_bonus: 0,
            melee_damage_multiplier: 1.0,
            ranged_damage_multiplier: 1.0,
            magic_damage_multiplier: 1.0,
            summon_damage_multiplier: 1.0,
            melee_crit_bonus: 0,
            ranged_crit_bonus: 0,
            magic_crit_bonus: 0,
            summon_crit_bonus: 0,
            melee_speed_bonus_percent: 0,
            movement_speed_multiplier: 1.0,
            jump_height_bonus_percent: 0,
            extra_jumps: 0,
            speed_boots: false,
            flight: false,
            flight_ticks: 0,
            water_walking: false,
            ice_skates: false,
            lava_immunity: false,
            lava_immunity_ticks: 0,
            knockback_immune: false,
            fire_block_immune: false,
            debuff_immune: false,
            water_breathing: false,
            werewolf: false,
            wall_slide: false,
            dash: DashKind::None,
            dodge_chance_percent: 0,
            damage_reduction_percent: 0,
            confusion_on_damage: false,
            mana_cost_multiplier: 1.0,
            auto_use_mana_potions: false,
            life_regen_bonus: 0,
            mana_regen_bonus: 0,
            potion_cooldown_multiplier: 1.0,
            potion_sickness_reduction_percent: 0,
            has_philosophers_stone: false,
            has_charm_of_myths: false,
            minion_slots_bonus: 0,
            sentry_slots_bonus: 0,
            ammo_save_chance_percent: 0,
            mining_speed_bonus_percent: 0,
            luck_bonus: 0.0,
            armor_set_bonus: None,
            meteor_space_gun_free: false,
            holy_protection: false,
            chlorophyte_leaf_crystal: false,
            spectre_lifesteal: false,
            beetle_shell: false,
            beetle_might_percent: 0,
            beetle_endurance_percent: 0,
            shroomite_stealth: false,
            vortex_stealth: false,
            nebula_buffs: false,
            solar_blaze: false,
            stardust_guardian: false,
        }
    }
}

impl PlayerEquipStats {
    /// Whether at least one extra jump is available.
    pub const fn has_double_jump(&self) -> bool {
        self.extra_jumps > 0
    }

    /// The active full armor set bonus, if any.
    pub const fn armor_set(&self) -> Option<ArmorSetBonus> {
        self.armor_set_bonus
    }

    /// Whether the given full armor set bonus is active.
    pub fn has_armor_set(&self, set: ArmorSetBonus) -> bool {
        self.armor_set_bonus == Some(set)
    }

    /// Apply permanent-upgrade bonuses to these equipment statistics.
    pub fn apply_upgrades(&mut self, upgrades: &PermanentUpgrades) {
        upgrades.apply_to_stats(self);
    }
}

/// Evaluate equipment and aggregate all armor, set-bonus, and accessory
/// effects into one deterministic stat block.
///
/// The armor array is ordered as `[head, body, legs]`. A full matching set is
/// required to activate an [`ArmorSetBonus`]; partial sets still contribute
/// their individual piece defense and class bonuses.
pub fn evaluate_equipment(
    armor: [Option<ItemId>; 3],
    accessories: &[Option<ItemId>],
) -> PlayerEquipStats {
    let mut stats = PlayerEquipStats::default();

    for piece in armor.into_iter().flatten() {
        apply_armor_piece(&mut stats, piece.get());
    }

    if let Some(set) = detect_armor_set(armor) {
        stats.armor_set_bonus = Some(set);
        apply_armor_set_bonus(&mut stats, armor, set);
    }

    for accessory in accessories.iter().flatten() {
        apply_accessory(&mut stats, accessory.get());
    }

    stats.damage_reduction_percent = stats.damage_reduction_percent.clamp(0, 100);
    stats
}

fn apply_armor_piece(stats: &mut PlayerEquipStats, raw: u16) {
    match raw {
        WOOD_HELMET | WOOD_BREASTPLATE | WOOD_GREAVES => {
            stats.defense += 1;
        }

        SHADOW_HELMET => {
            stats.defense += 5;
            stats.melee_speed_bonus_percent += 5;
        }
        SHADOW_SCALEMAIL => {
            stats.defense += 7;
            stats.melee_speed_bonus_percent += 5;
        }
        SHADOW_GREAVES => {
            stats.defense += 7;
            stats.melee_speed_bonus_percent += 5;
        }

        CRIMSON_HELMET => {
            stats.defense += 5;
            stats.melee_damage_multiplier += 0.02;
        }
        CRIMSON_SCALEMAIL => {
            stats.defense += 7;
            stats.melee_damage_multiplier += 0.02;
        }
        CRIMSON_GREAVES => {
            stats.defense += 7;
            stats.melee_damage_multiplier += 0.02;
        }

        JUNGLE_HAT => {
            stats.defense += 2;
            stats.magic_crit_bonus += 2;
        }
        JUNGLE_SHIRT => {
            stats.defense += 4;
            stats.magic_crit_bonus += 2;
            stats.mana_cost_multiplier *= 0.96;
        }
        JUNGLE_PANTS => {
            stats.defense += 3;
            stats.magic_crit_bonus += 2;
            stats.mana_cost_multiplier *= 0.96;
        }

        METEOR_HELMET => {
            stats.defense += 5;
            stats.magic_damage_multiplier += 0.07;
        }
        METEOR_SUIT => {
            stats.defense += 6;
            stats.magic_damage_multiplier += 0.07;
        }
        METEOR_LEGGINGS => {
            stats.defense += 5;
            stats.magic_damage_multiplier += 0.07;
        }

        NECRO_HELMET => {
            stats.defense += 5;
            stats.ranged_crit_bonus += 3;
        }
        NECRO_BREASTPLATE => {
            stats.defense += 6;
            stats.ranged_crit_bonus += 3;
        }
        NECRO_GREAVES => {
            stats.defense += 5;
            stats.ranged_crit_bonus += 3;
        }

        MOLTEN_HELMET => {
            stats.defense += 9;
            stats.melee_damage_multiplier += 0.04;
        }
        MOLTEN_BREASTPLATE => {
            stats.defense += 10;
            stats.melee_damage_multiplier += 0.04;
        }
        MOLTEN_GREAVES => {
            stats.defense += 9;
            stats.melee_damage_multiplier += 0.04;
        }

        HALLOWED_MASK => {
            stats.defense += 10;
            stats.melee_damage_multiplier += 0.10;
            stats.melee_speed_bonus_percent += 10;
        }
        HALLOWED_HELMET => {
            stats.defense += 8;
            stats.ranged_damage_multiplier += 0.10;
            stats.ranged_crit_bonus += 5;
        }
        HALLOWED_HEADGEAR => {
            stats.defense += 8;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
        }
        HALLOWED_HOOD => {
            stats.defense += 8;
            stats.summon_damage_multiplier += 0.10;
            stats.minion_slots_bonus += 1;
        }
        HALLOWED_PLATE_MAIL => {
            stats.defense += 14;
        }
        HALLOWED_GREAVES => {
            stats.defense += 11;
        }

        CHLOROPHYTE_MASK => {
            stats.defense += 10;
            stats.melee_damage_multiplier += 0.10;
            stats.melee_crit_bonus += 5;
        }
        CHLOROPHYTE_HELMET => {
            stats.defense += 8;
            stats.ranged_damage_multiplier += 0.10;
            stats.ranged_crit_bonus += 5;
        }
        CHLOROPHYTE_HEADGEAR => {
            stats.defense += 8;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
        }
        CHLOROPHYTE_PLATE_MAIL => {
            stats.defense += 14;
        }
        CHLOROPHYTE_GREAVES => {
            stats.defense += 10;
            stats.movement_speed_multiplier += 0.05;
        }

        SPECTRE_MASK => {
            stats.defense += 8;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
        }
        SPECTRE_HOOD => {
            stats.defense += 8;
            stats.magic_damage_multiplier *= 0.60;
        }
        SPECTRE_ROBE => {
            stats.defense += 12;
            stats.magic_damage_multiplier += 0.05;
            stats.mana_cost_multiplier *= 0.95;
        }
        SPECTRE_PANTS => {
            stats.defense += 10;
            stats.magic_damage_multiplier += 0.05;
            stats.magic_crit_bonus += 2;
        }

        SHROOMITE_HEADGEAR | SHROOMITE_MASK | SHROOMITE_HELMET => {
            stats.defense += 8;
            stats.ranged_damage_multiplier += 0.05;
            stats.ranged_crit_bonus += 2;
        }
        SHROOMITE_PLATE_MAIL => {
            stats.defense += 14;
            stats.ranged_damage_multiplier += 0.05;
            stats.ranged_crit_bonus += 2;
            stats.ammo_save_chance_percent += 10;
        }
        SHROOMITE_GREAVES => {
            stats.defense += 11;
            stats.ranged_damage_multiplier += 0.05;
            stats.ranged_crit_bonus += 2;
            stats.movement_speed_multiplier += 0.05;
        }

        BEETLE_HELMET => {
            stats.defense += 8;
            stats.melee_damage_multiplier += 0.05;
        }
        BEETLE_SCALE_MAIL => {
            stats.defense += 16;
            stats.melee_damage_multiplier += 0.05;
            stats.melee_speed_bonus_percent += 5;
        }
        BEETLE_SHELL => {
            stats.defense += 20;
        }
        BEETLE_LEGGINGS => {
            stats.defense += 12;
            stats.melee_damage_multiplier += 0.05;
            stats.melee_speed_bonus_percent += 5;
        }

        SOLAR_FLARE_HELMET => {
            stats.defense += 24;
            stats.melee_damage_multiplier += 0.08;
            stats.melee_crit_bonus += 5;
            stats.melee_speed_bonus_percent += 10;
        }
        SOLAR_FLARE_BREASTPLATE => {
            stats.defense += 34;
            stats.melee_damage_multiplier += 0.08;
            stats.melee_crit_bonus += 5;
        }
        SOLAR_FLARE_LEGGINGS => {
            stats.defense += 20;
            stats.melee_damage_multiplier += 0.06;
            stats.melee_speed_bonus_percent += 10;
            stats.movement_speed_multiplier += 0.10;
        }

        VORTEX_HELMET => {
            stats.defense += 22;
            stats.ranged_damage_multiplier += 0.12;
            stats.ranged_crit_bonus += 5;
        }
        VORTEX_BREASTPLATE => {
            stats.defense += 25;
            stats.ranged_damage_multiplier += 0.12;
            stats.ranged_crit_bonus += 5;
            stats.ammo_save_chance_percent += 20;
        }
        VORTEX_LEGGINGS => {
            stats.defense += 15;
            stats.ranged_damage_multiplier += 0.12;
            stats.ranged_crit_bonus += 5;
            stats.movement_speed_multiplier += 0.10;
        }

        NEBULA_HELMET => {
            stats.defense += 22;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
        }
        NEBULA_BREASTPLATE => {
            stats.defense += 25;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
            stats.mana_cost_multiplier *= 0.90;
        }
        NEBULA_LEGGINGS => {
            stats.defense += 15;
            stats.magic_damage_multiplier += 0.10;
            stats.magic_crit_bonus += 5;
            stats.movement_speed_multiplier += 0.10;
        }

        STARDUST_HELMET => {
            stats.defense += 22;
            stats.summon_damage_multiplier += 0.22;
            stats.minion_slots_bonus += 1;
        }
        STARDUST_PLATE => {
            stats.defense += 25;
            stats.summon_damage_multiplier += 0.22;
        }
        STARDUST_LEGGINGS => {
            stats.defense += 15;
            stats.summon_damage_multiplier += 0.22;
            stats.minion_slots_bonus += 1;
            stats.movement_speed_multiplier += 0.10;
        }

        _ => {}
    }
}

fn detect_armor_set(armor: [Option<ItemId>; 3]) -> Option<ArmorSetBonus> {
    let head = armor[0]?.get();
    let body = armor[1]?.get();
    let legs = armor[2]?.get();

    match (head, body, legs) {
        (WOOD_HELMET, WOOD_BREASTPLATE, WOOD_GREAVES) => Some(ArmorSetBonus::Wood),
        (SHADOW_HELMET, SHADOW_SCALEMAIL, SHADOW_GREAVES) => Some(ArmorSetBonus::Shadow),
        (CRIMSON_HELMET, CRIMSON_SCALEMAIL, CRIMSON_GREAVES) => Some(ArmorSetBonus::Crimson),
        (JUNGLE_HAT, JUNGLE_SHIRT, JUNGLE_PANTS) => Some(ArmorSetBonus::Jungle),
        (METEOR_HELMET, METEOR_SUIT, METEOR_LEGGINGS) => Some(ArmorSetBonus::Meteor),
        (NECRO_HELMET, NECRO_BREASTPLATE, NECRO_GREAVES) => Some(ArmorSetBonus::Necro),
        (MOLTEN_HELMET, MOLTEN_BREASTPLATE, MOLTEN_GREAVES) => Some(ArmorSetBonus::Molten),
        (
            HALLOWED_MASK | HALLOWED_HELMET | HALLOWED_HEADGEAR | HALLOWED_HOOD,
            HALLOWED_PLATE_MAIL,
            HALLOWED_GREAVES,
        ) => Some(ArmorSetBonus::Hallowed),
        (
            CHLOROPHYTE_MASK | CHLOROPHYTE_HELMET | CHLOROPHYTE_HEADGEAR,
            CHLOROPHYTE_PLATE_MAIL,
            CHLOROPHYTE_GREAVES,
        ) => Some(ArmorSetBonus::Chlorophyte),
        (SPECTRE_MASK | SPECTRE_HOOD, SPECTRE_ROBE, SPECTRE_PANTS) => Some(ArmorSetBonus::Spectre),
        (
            SHROOMITE_HEADGEAR | SHROOMITE_MASK | SHROOMITE_HELMET,
            SHROOMITE_PLATE_MAIL,
            SHROOMITE_GREAVES,
        ) => Some(ArmorSetBonus::Shroomite),
        (BEETLE_HELMET, BEETLE_SCALE_MAIL | BEETLE_SHELL, BEETLE_LEGGINGS) => {
            Some(ArmorSetBonus::Beetle)
        }
        (SOLAR_FLARE_HELMET, SOLAR_FLARE_BREASTPLATE, SOLAR_FLARE_LEGGINGS) => {
            Some(ArmorSetBonus::Solar)
        }
        (VORTEX_HELMET, VORTEX_BREASTPLATE, VORTEX_LEGGINGS) => Some(ArmorSetBonus::Vortex),
        (NEBULA_HELMET, NEBULA_BREASTPLATE, NEBULA_LEGGINGS) => Some(ArmorSetBonus::Nebula),
        (STARDUST_HELMET, STARDUST_PLATE, STARDUST_LEGGINGS) => Some(ArmorSetBonus::Stardust),
        _ => None,
    }
}

fn apply_armor_set_bonus(
    stats: &mut PlayerEquipStats,
    armor: [Option<ItemId>; 3],
    set: ArmorSetBonus,
) {
    match set {
        ArmorSetBonus::Wood => {
            stats.defense += 1;
        }
        ArmorSetBonus::Shadow => {
            stats.melee_speed_bonus_percent += 15;
            stats.movement_speed_multiplier += 0.10;
        }
        ArmorSetBonus::Crimson => {
            stats.melee_damage_multiplier += 0.06;
            stats.ranged_damage_multiplier += 0.06;
            stats.magic_damage_multiplier += 0.06;
            stats.summon_damage_multiplier += 0.06;
            stats.melee_crit_bonus += 2;
            stats.ranged_crit_bonus += 2;
            stats.magic_crit_bonus += 2;
        }
        ArmorSetBonus::Jungle => {
            stats.magic_damage_multiplier += 0.06;
            stats.magic_crit_bonus += 6;
            stats.mana_cost_multiplier *= 0.92;
        }
        ArmorSetBonus::Meteor => {
            stats.meteor_space_gun_free = true;
        }
        ArmorSetBonus::Necro => {
            stats.ammo_save_chance_percent += 20;
        }
        ArmorSetBonus::Molten => {
            stats.melee_damage_multiplier += 0.05;
        }
        ArmorSetBonus::Hallowed => {
            stats.holy_protection = true;
        }
        ArmorSetBonus::Chlorophyte => {
            stats.chlorophyte_leaf_crystal = true;
        }
        ArmorSetBonus::Spectre => {
            stats.spectre_lifesteal = armor[0].map(|item| item.get()) == Some(SPECTRE_HOOD);
        }
        ArmorSetBonus::Shroomite => {
            stats.shroomite_stealth = true;
        }
        ArmorSetBonus::Beetle => {
            let body = armor[1].map(|item| item.get());
            if body == Some(BEETLE_SHELL) {
                stats.beetle_shell = true;
                stats.beetle_endurance_percent += 45;
            } else {
                stats.beetle_might_percent += 30;
            }
        }
        ArmorSetBonus::Solar => {
            stats.solar_blaze = true;
            stats.damage_reduction_percent += 30;
            set_dash(stats, DashKind::SolarFlare);
        }
        ArmorSetBonus::Vortex => {
            stats.vortex_stealth = true;
        }
        ArmorSetBonus::Nebula => {
            stats.nebula_buffs = true;
        }
        ArmorSetBonus::Stardust => {
            stats.stardust_guardian = true;
        }
    }
}

fn dash_priority(dash: DashKind) -> u8 {
    match dash {
        DashKind::None => 0,
        DashKind::ShieldOfCthulhu => 1,
        DashKind::MasterNinjaGear => 2,
        DashKind::SolarFlare => 3,
    }
}

fn set_dash(stats: &mut PlayerEquipStats, dash: DashKind) {
    if dash_priority(dash) > dash_priority(stats.dash) {
        stats.dash = dash;
    }
}

fn apply_accessory(stats: &mut PlayerEquipStats, raw: u16) {
    match raw {
        // Running-speed boots
        HERMES_BOOTS | FLURRY_BOOTS | SAILFISH_BOOTS | DUNERIDER_BOOTS => {
            stats.speed_boots = true;
            stats.movement_speed_multiplier += 0.08;
        }
        SPECTRE_BOOTS | LIGHTNING_BOOTS => {
            stats.speed_boots = true;
            stats.movement_speed_multiplier += 0.08;
            stats.flight = true;
            stats.flight_ticks = stats.flight_ticks.max(BOOTS_FLIGHT_TICKS);
        }
        FROSTSPARK_BOOTS => {
            stats.speed_boots = true;
            stats.movement_speed_multiplier += 0.08;
            stats.flight = true;
            stats.flight_ticks = stats.flight_ticks.max(BOOTS_FLIGHT_TICKS);
            stats.ice_skates = true;
        }
        TERRASPARK_BOOTS => {
            stats.speed_boots = true;
            stats.movement_speed_multiplier += 0.08;
            stats.flight = true;
            stats.flight_ticks = stats.flight_ticks.max(BOOTS_FLIGHT_TICKS);
            stats.ice_skates = true;
            stats.water_walking = true;
            stats.lava_immunity = true;
            stats.lava_immunity_ticks = stats
                .lava_immunity_ticks
                .max(TERRASPARK_LAVA_IMMUNITY_TICKS);
        }

        // Double-jump bottles and balloons
        CLOUD_IN_A_BOTTLE
        | BLIZZARD_IN_A_BOTTLE
        | SANDSTORM_IN_A_BOTTLE
        | FART_IN_A_JAR
        | TSUNAMI_IN_A_BOTTLE => {
            stats.extra_jumps = stats.extra_jumps.saturating_add(SINGLE_BOTTLE_EXTRA_JUMPS);
        }
        SHINY_RED_BALLOON => {
            stats.jump_height_bonus_percent += RED_BALLOON_JUMP_BONUS_PERCENT;
        }
        BUNDLE_OF_BALLOONS => {
            stats.extra_jumps = stats
                .extra_jumps
                .saturating_add(BUNDLE_BALLOONS_EXTRA_JUMPS);
            stats.jump_height_bonus_percent += BUNDLE_BALLOONS_JUMP_BONUS_PERCENT;
        }

        // Shields, mobility, and defense
        SHIELD_OF_CTHULHU => {
            stats.defense += 2;
            set_dash(stats, DashKind::ShieldOfCthulhu);
        }
        COBALT_SHIELD => {
            stats.defense += 1;
            stats.knockback_immune = true;
        }
        OBSIDIAN_SHIELD => {
            stats.defense += 2;
            stats.knockback_immune = true;
            stats.fire_block_immune = true;
        }
        ANKH_SHIELD => {
            stats.defense += 4;
            stats.knockback_immune = true;
            stats.fire_block_immune = true;
            stats.debuff_immune = true;
        }
        MASTER_NINJA_GEAR => {
            set_dash(stats, DashKind::MasterNinjaGear);
            stats.dodge_chance_percent = stats.dodge_chance_percent.saturating_add(10);
            stats.wall_slide = true;
        }
        WORM_SCARF => {
            stats.damage_reduction_percent += 17;
        }
        BRAIN_OF_CONFUSION => {
            stats.dodge_chance_percent = stats.dodge_chance_percent.saturating_add(17);
            stats.confusion_on_damage = true;
        }
        CELESTIAL_SHELL => {
            stats.defense += 4;
            stats.melee_damage_multiplier += 0.10;
            stats.ranged_damage_multiplier += 0.10;
            stats.magic_damage_multiplier += 0.10;
            stats.summon_damage_multiplier += 0.10;
            stats.melee_crit_bonus += 2;
            stats.ranged_crit_bonus += 2;
            stats.magic_crit_bonus += 2;
            stats.melee_speed_bonus_percent += 10;
            stats.life_regen_bonus += 1;
            stats.water_breathing = true;
            stats.werewolf = true;
        }

        // Emblems and utility
        WARRIOR_EMBLEM => {
            stats.melee_damage_multiplier += 0.15;
        }
        RANGER_EMBLEM => {
            stats.ranged_damage_multiplier += 0.15;
        }
        SORCERER_EMBLEM => {
            stats.magic_damage_multiplier += 0.15;
        }
        SUMMONER_EMBLEM => {
            stats.summon_damage_multiplier += 0.15;
        }
        MANA_FLOWER => {
            stats.mana_cost_multiplier *= 0.92;
            stats.auto_use_mana_potions = true;
        }
        PHILOSOPHERS_STONE => {
            stats.has_philosophers_stone = true;
            stats.potion_cooldown_multiplier = stats.potion_cooldown_multiplier.min(0.75);
            stats.potion_sickness_reduction_percent =
                stats.potion_sickness_reduction_percent.max(25);
        }
        CHARM_OF_MYTHS => {
            stats.has_charm_of_myths = true;
            stats.life_regen_bonus += 1;
            stats.potion_cooldown_multiplier = stats.potion_cooldown_multiplier.min(0.75);
            stats.potion_sickness_reduction_percent =
                stats.potion_sickness_reduction_percent.max(25);
        }

        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Permanent upgrades
// ---------------------------------------------------------------------------

/// Persistent per-character upgrade progress.
///
/// Life and mana fields count consumed upgrades up to their game caps; the
/// remaining fields are one-time permanent unlocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermanentUpgrades {
    /// Consumed Life Crystals (0..=15, +20 max life each).
    pub life_crystals: u32,
    /// Consumed Life Fruits (0..=20, +5 max life each).
    pub life_fruits: u32,
    /// Consumed Mana Crystals (0..=9, +20 max mana each).
    pub mana_crystals: u32,
    /// Whether the Demon Heart has been consumed (+1 accessory slot).
    pub demon_heart: bool,
    /// Whether Artisan Loaf has been consumed (+10% mining speed).
    pub artisan_loaf: bool,
    /// Whether Vital Crystal has been consumed (+1 life regeneration).
    pub vital_crystal: bool,
    /// Whether Aegis Fruit has been consumed (+4 defense).
    pub aegis_fruit: bool,
    /// Whether Arcane Crystal has been consumed (+1 mana regeneration).
    pub arcane_crystal: bool,
    /// Whether Ambrosia has been consumed (+0.05 luck).
    pub ambrosia: bool,
    /// Whether Galaxy Pearl has been consumed (+0.03 luck).
    pub galaxy_pearl: bool,
}

impl PermanentUpgrades {
    /// Base max life before any permanent upgrades.
    pub const BASE_MAX_LIFE: i32 = 100;
    /// Base max mana before any Mana Crystals.
    pub const BASE_MAX_MANA: i32 = 20;
    /// Life cap reached using Life Crystals only.
    pub const LIFE_CRYSTAL_CAP: i32 = LIFE_CRYSTAL_CAP;
    /// Absolute life cap after Life Fruit.
    pub const MAX_LIFE: i32 = LIFE_CAP;
    /// Absolute mana cap after Mana Crystals.
    pub const MAX_MANA: i32 = MANA_CAP;
    /// Maximum consumable Life Crystals.
    pub const MAX_LIFE_CRYSTALS: u32 = LIFE_CRYSTALS_MAX;
    /// Maximum consumable Life Fruits.
    pub const MAX_LIFE_FRUITS: u32 = LIFE_FRUITS_MAX;
    /// Maximum consumable Mana Crystals.
    pub const MAX_MANA_CRYSTALS: u32 = MANA_CRYSTALS_MAX;

    /// Bonus maximum life from consumed Life Crystals and Life Fruits.
    pub fn max_life_bonus(&self) -> i32 {
        let crystals = self.life_crystals.min(LIFE_CRYSTALS_MAX) as i32;
        let fruits = self.life_fruits.min(LIFE_FRUITS_MAX) as i32;
        crystals * LIFE_CRYSTAL_BONUS + fruits * LIFE_FRUIT_BONUS
    }

    /// Bonus maximum mana from consumed Mana Crystals.
    pub fn max_mana_bonus(&self) -> i32 {
        let crystals = self.mana_crystals.min(MANA_CRYSTALS_MAX) as i32;
        crystals * MANA_CRYSTAL_BONUS
    }

    /// Total maximum life implied by the upgrade tracker.
    pub fn max_life(&self) -> i32 {
        (Self::BASE_MAX_LIFE + self.max_life_bonus()).min(Self::MAX_LIFE)
    }

    /// Total maximum mana implied by the upgrade tracker.
    pub fn max_mana(&self) -> i32 {
        (Self::BASE_MAX_MANA + self.max_mana_bonus()).min(Self::MAX_MANA)
    }

    /// Defense bonus from Aegis Fruit.
    pub fn defense_bonus(&self) -> i32 {
        if self.aegis_fruit { 4 } else { 0 }
    }

    /// Life regeneration bonus from Vital Crystal.
    pub fn life_regen_bonus(&self) -> i32 {
        if self.vital_crystal { 1 } else { 0 }
    }

    /// Mana regeneration bonus from Arcane Crystal.
    pub fn mana_regen_bonus(&self) -> i32 {
        if self.arcane_crystal { 1 } else { 0 }
    }

    /// Mining speed bonus percent from Artisan Loaf.
    pub fn mining_speed_bonus_percent(&self) -> i32 {
        if self.artisan_loaf { 10 } else { 0 }
    }

    /// Extra accessory slots from Demon Heart.
    pub fn extra_accessory_slots(&self) -> i32 {
        if self.demon_heart { 1 } else { 0 }
    }

    /// Luck bonus from Ambrosia and Galaxy Pearl.
    pub fn luck_bonus(&self) -> f32 {
        let mut luck = 0.0;
        if self.ambrosia {
            luck += 0.05;
        }
        if self.galaxy_pearl {
            luck += 0.03;
        }
        luck
    }

    /// Apply these permanent upgrades to an equipment stat block.
    pub fn apply_to_stats(&self, stats: &mut PlayerEquipStats) {
        stats.max_life_bonus += self.max_life_bonus();
        stats.max_mana_bonus += self.max_mana_bonus();
        stats.defense += self.defense_bonus();
        stats.life_regen_bonus += self.life_regen_bonus();
        stats.mana_regen_bonus += self.mana_regen_bonus();
        stats.mining_speed_bonus_percent += self.mining_speed_bonus_percent();
        stats.luck_bonus += self.luck_bonus();
    }
}

// ---------------------------------------------------------------------------
// Consumables
// ---------------------------------------------------------------------------

/// Environment flags for consumable validation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsumableContext {
    /// Whether it is daytime (night-only items require this to be `false`).
    pub is_day: bool,
    /// Whether the player is in the Corruption.
    pub in_corruption: bool,
    /// Whether the player is in the Crimson.
    pub in_crimson: bool,
    /// Whether the player is in the Underground Jungle.
    pub in_jungle: bool,
    /// Whether the player is inside the Jungle Temple.
    pub in_temple: bool,
    /// Whether the world is in Hardmode.
    pub hardmode: bool,
    /// Whether Philosopher's Stone's 25% healing cooldown reduction applies.
    pub has_philosopher_stone: bool,
}

/// Boss summoned by a boss-summon consumable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BossSummon {
    /// King Slime.
    KingSlime,
    /// Eye of Cthulhu.
    EyeOfCthulhu,
    /// Eater of Worlds.
    EaterOfWorlds,
    /// Brain of Cthulhu.
    BrainOfCthulhu,
    /// Queen Bee.
    QueenBee,
    /// The Twins.
    TheTwins,
    /// The Destroyer.
    TheDestroyer,
    /// Skeletron Prime.
    SkeletronPrime,
    /// Plantera.
    Plantera,
    /// Moon Lord.
    MoonLord,
}

/// Result of attempting to consume an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsumableOutcome {
    /// The item was consumed and its effect applied.
    Used,
    /// A boss-summon item was consumed successfully.
    Summoned(BossSummon),
    /// A healing potion is blocked by active Potion Sickness.
    OnCooldown,
    /// A night-only summon was used during the day.
    WrongTime,
    /// A biome-restricted summon was used in the wrong biome.
    WrongBiome,
    /// Lihzahrd Cell was used outside the Jungle Temple.
    RequiresTemple,
    /// A Hardmode-only item was used before Hardmode.
    RequiresHardmode,
    /// Life Fruit was used before the 400-life Life Crystal cap was reached.
    NotReady,
    /// The permanent upgrade has already reached its cap or was consumed.
    AlreadyAtMaximum,
    /// No free buff slot was available for the consumable's buff.
    BuffsFull,
    /// The item is not a supported consumable.
    NotConsumable,
}

impl ConsumableOutcome {
    /// Whether the item was consumed successfully.
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Used | Self::Summoned(_))
    }

    /// Whether the attempt failed without consuming the item.
    pub const fn is_failure(self) -> bool {
        !self.is_success()
    }
}

fn buff_id(raw: u16) -> BuffId {
    match BuffId::new(raw) {
        Ok(id) => id,
        Err(_) => BuffId::MIN,
    }
}

fn apply_timed_buff(raw: u16, duration_ticks: u32, buffs: &mut BuffSet) -> ConsumableOutcome {
    if buffs.add(buff_id(raw), duration_ticks) {
        ConsumableOutcome::Used
    } else {
        ConsumableOutcome::BuffsFull
    }
}

fn use_healing_potion(
    amount: i32,
    vitals: &mut Vitals,
    buffs: &mut BuffSet,
    ctx: &ConsumableContext,
) -> ConsumableOutcome {
    let sickness = buff_id(POTION_SICKNESS_RAW);
    if buffs.has_buff(sickness) {
        return ConsumableOutcome::OnCooldown;
    }

    let duration = if ctx.has_philosopher_stone {
        REDUCED_POTION_SICKNESS_TICKS
    } else {
        POTION_SICKNESS_TICKS
    };
    if !buffs.add(sickness, duration) {
        return ConsumableOutcome::BuffsFull;
    }

    let max_life = vitals.max_life.max(0);
    vitals.life = vitals.life.saturating_add(amount).min(max_life);
    ConsumableOutcome::Used
}

fn use_mana_potion(amount: i32, vitals: &mut Vitals, buffs: &mut BuffSet) -> ConsumableOutcome {
    let sickness = buff_id(MANA_SICKNESS_RAW);
    if !buffs.add(sickness, MANA_SICKNESS_TICKS) {
        return ConsumableOutcome::BuffsFull;
    }

    let max_mana = vitals.max_mana.max(0);
    vitals.mana = vitals.mana.saturating_add(amount).min(max_mana);
    ConsumableOutcome::Used
}

fn use_life_crystal(vitals: &mut Vitals, upgrades: &mut PermanentUpgrades) -> ConsumableOutcome {
    if upgrades.life_crystals >= LIFE_CRYSTALS_MAX || vitals.max_life >= LIFE_CRYSTAL_CAP {
        return ConsumableOutcome::AlreadyAtMaximum;
    }

    let new_max = (vitals.max_life + LIFE_CRYSTAL_BONUS).min(LIFE_CRYSTAL_CAP);
    if new_max <= vitals.max_life {
        return ConsumableOutcome::AlreadyAtMaximum;
    }

    let delta = new_max - vitals.max_life;
    vitals.max_life = new_max;
    vitals.life = vitals.life.max(0).saturating_add(delta).min(new_max);
    upgrades.life_crystals += 1;
    ConsumableOutcome::Used
}

fn use_life_fruit(vitals: &mut Vitals, upgrades: &mut PermanentUpgrades) -> ConsumableOutcome {
    if upgrades.life_fruits >= LIFE_FRUITS_MAX || vitals.max_life >= LIFE_CAP {
        return ConsumableOutcome::AlreadyAtMaximum;
    }
    if vitals.max_life < LIFE_CRYSTAL_CAP {
        return ConsumableOutcome::NotReady;
    }

    let new_max = (vitals.max_life + LIFE_FRUIT_BONUS).min(LIFE_CAP);
    if new_max <= vitals.max_life {
        return ConsumableOutcome::AlreadyAtMaximum;
    }

    let delta = new_max - vitals.max_life;
    vitals.max_life = new_max;
    vitals.life = vitals.life.max(0).saturating_add(delta).min(new_max);
    upgrades.life_fruits += 1;
    ConsumableOutcome::Used
}

fn use_mana_crystal(vitals: &mut Vitals, upgrades: &mut PermanentUpgrades) -> ConsumableOutcome {
    if upgrades.mana_crystals >= MANA_CRYSTALS_MAX || vitals.max_mana >= MANA_CAP {
        return ConsumableOutcome::AlreadyAtMaximum;
    }

    let new_max = (vitals.max_mana + MANA_CRYSTAL_BONUS).min(MANA_CAP);
    if new_max <= vitals.max_mana {
        return ConsumableOutcome::AlreadyAtMaximum;
    }

    let delta = new_max - vitals.max_mana;
    vitals.max_mana = new_max;
    vitals.mana = vitals.mana.max(0).saturating_add(delta).min(new_max);
    upgrades.mana_crystals += 1;
    ConsumableOutcome::Used
}

fn use_one_time_upgrade(flag: &mut bool) -> ConsumableOutcome {
    if *flag {
        ConsumableOutcome::AlreadyAtMaximum
    } else {
        *flag = true;
        ConsumableOutcome::Used
    }
}

/// Consume a Terraria item, mutating the player's vitals, buffs, and permanent
/// upgrade progress as appropriate.
///
/// Validation failures return a non-success [`ConsumableOutcome`] and leave all
/// player state unchanged. Boss summons return [`ConsumableOutcome::Summoned`];
/// other valid consumables return [`ConsumableOutcome::Used`].
pub fn use_consumable_item(
    item: ItemId,
    vitals: &mut Vitals,
    buffs: &mut BuffSet,
    upgrades: &mut PermanentUpgrades,
    ctx: &ConsumableContext,
) -> ConsumableOutcome {
    match item.get() {
        // Healing potions
        LESSER_HEALING_POTION => use_healing_potion(50, vitals, buffs, ctx),
        HEALING_POTION => use_healing_potion(100, vitals, buffs, ctx),
        GREATER_HEALING_POTION => use_healing_potion(150, vitals, buffs, ctx),
        SUPER_HEALING_POTION => use_healing_potion(200, vitals, buffs, ctx),

        // Mana potions
        LESSER_MANA_POTION => use_mana_potion(50, vitals, buffs),
        MANA_POTION => use_mana_potion(100, vitals, buffs),
        GREATER_MANA_POTION => use_mana_potion(200, vitals, buffs),
        SUPER_MANA_POTION => use_mana_potion(300, vitals, buffs),

        // Permanent upgrades
        LIFE_CRYSTAL => use_life_crystal(vitals, upgrades),
        LIFE_FRUIT => use_life_fruit(vitals, upgrades),
        MANA_CRYSTAL => use_mana_crystal(vitals, upgrades),
        DEMON_HEART => use_one_time_upgrade(&mut upgrades.demon_heart),
        ARTISAN_LOAF => use_one_time_upgrade(&mut upgrades.artisan_loaf),
        VITAL_CRYSTAL => use_one_time_upgrade(&mut upgrades.vital_crystal),
        AEGIS_FRUIT => use_one_time_upgrade(&mut upgrades.aegis_fruit),
        ARCANE_CRYSTAL => use_one_time_upgrade(&mut upgrades.arcane_crystal),
        AMBROSIA => use_one_time_upgrade(&mut upgrades.ambrosia),
        GALAXY_PEARL => use_one_time_upgrade(&mut upgrades.galaxy_pearl),

        // Buff potions
        IRONSKIN_POTION => apply_timed_buff(IRONSKIN_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        SWIFTNESS_POTION => apply_timed_buff(SWIFTNESS_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        REGENERATION_POTION => apply_timed_buff(REGENERATION_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        ENDURANCE_POTION => apply_timed_buff(ENDURANCE_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        WRATH_POTION => apply_timed_buff(WRATH_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        RAGE_POTION => apply_timed_buff(RAGE_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        LIFEFORCE_POTION => apply_timed_buff(LIFEFORCE_BUFF_RAW, STAT_BUFF_TICKS, buffs),
        FEATHERFALL_POTION => apply_timed_buff(FEATHERFALL_BUFF_RAW, UTILITY_BUFF_TICKS, buffs),
        GRAVITATION_POTION => apply_timed_buff(GRAVITATION_BUFF_RAW, GRAVITATION_BUFF_TICKS, buffs),
        SPELUNKER_POTION => apply_timed_buff(SPELUNKER_BUFF_RAW, UTILITY_BUFF_TICKS, buffs),
        SHINE_POTION => apply_timed_buff(SHINE_BUFF_RAW, UTILITY_BUFF_TICKS, buffs),
        NIGHT_OWL_POTION => apply_timed_buff(NIGHT_OWL_BUFF_RAW, UTILITY_BUFF_TICKS, buffs),
        WATER_WALKING_POTION => apply_timed_buff(WATER_WALKING_BUFF_RAW, UTILITY_BUFF_TICKS, buffs),
        OBSIDIAN_SKIN_POTION => apply_timed_buff(OBSIDIAN_SKIN_BUFF_RAW, STAT_BUFF_TICKS, buffs),

        // Boss summons
        SLIME_CROWN => ConsumableOutcome::Summoned(BossSummon::KingSlime),
        SUSPICIOUS_LOOKING_EYE => {
            if ctx.is_day {
                ConsumableOutcome::WrongTime
            } else {
                ConsumableOutcome::Summoned(BossSummon::EyeOfCthulhu)
            }
        }
        WORM_FOOD => {
            if ctx.in_corruption {
                ConsumableOutcome::Summoned(BossSummon::EaterOfWorlds)
            } else {
                ConsumableOutcome::WrongBiome
            }
        }
        BLOODY_SPINE => {
            if ctx.in_crimson {
                ConsumableOutcome::Summoned(BossSummon::BrainOfCthulhu)
            } else {
                ConsumableOutcome::WrongBiome
            }
        }
        ABEEMINATION => {
            if ctx.in_jungle {
                ConsumableOutcome::Summoned(BossSummon::QueenBee)
            } else {
                ConsumableOutcome::WrongBiome
            }
        }
        MECHANICAL_EYE => {
            if ctx.is_day {
                ConsumableOutcome::WrongTime
            } else if !ctx.hardmode {
                ConsumableOutcome::RequiresHardmode
            } else {
                ConsumableOutcome::Summoned(BossSummon::TheTwins)
            }
        }
        MECHANICAL_WORM => {
            if ctx.is_day {
                ConsumableOutcome::WrongTime
            } else if !ctx.hardmode {
                ConsumableOutcome::RequiresHardmode
            } else {
                ConsumableOutcome::Summoned(BossSummon::TheDestroyer)
            }
        }
        MECHANICAL_SKULL => {
            if ctx.is_day {
                ConsumableOutcome::WrongTime
            } else if !ctx.hardmode {
                ConsumableOutcome::RequiresHardmode
            } else {
                ConsumableOutcome::Summoned(BossSummon::SkeletronPrime)
            }
        }
        LIHZAHRD_CELL => {
            if !ctx.in_temple {
                ConsumableOutcome::RequiresTemple
            } else if !ctx.hardmode {
                ConsumableOutcome::RequiresHardmode
            } else {
                ConsumableOutcome::Summoned(BossSummon::Plantera)
            }
        }
        CELESTIAL_SIGIL => {
            if ctx.hardmode {
                ConsumableOutcome::Summoned(BossSummon::MoonLord)
            } else {
                ConsumableOutcome::RequiresHardmode
            }
        }

        _ => ConsumableOutcome::NotConsumable,
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn item(raw: u16) -> ItemId {
        ItemId::new(raw).expect("verified item id")
    }

    fn buff(raw: u16) -> BuffId {
        BuffId::new(raw).expect("verified buff id")
    }

    fn armor_set(head: u16, body: u16, legs: u16) -> [Option<ItemId>; 3] {
        [Some(item(head)), Some(item(body)), Some(item(legs))]
    }

    fn assert_multiplier(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.0001,
            "expected multiplier {expected}, got {actual}"
        );
    }

    #[test]
    fn terraspark_ninja_gear_and_worm_scarf_aggregate() {
        let accessories = [
            Some(item(TERRASPARK_BOOTS)),
            Some(item(MASTER_NINJA_GEAR)),
            Some(item(WORM_SCARF)),
        ];
        let stats = evaluate_equipment([None, None, None], &accessories);

        assert_eq!(stats.armor_set_bonus, None);
        assert_eq!(stats.dash, DashKind::MasterNinjaGear);
        assert_eq!(stats.dodge_chance_percent, 10);
        assert_eq!(stats.damage_reduction_percent, 17);
        assert!(stats.wall_slide);
        assert!(stats.speed_boots);
        assert!(stats.flight);
        assert_eq!(stats.flight_ticks, BOOTS_FLIGHT_TICKS);
        assert!(stats.water_walking);
        assert!(stats.ice_skates);
        assert!(stats.lava_immunity);
        assert_eq!(stats.lava_immunity_ticks, TERRASPARK_LAVA_IMMUNITY_TICKS);
        assert!(stats.movement_speed_multiplier > 1.0);
        assert_multiplier(stats.movement_speed_multiplier, 1.08);
    }

    #[test]
    fn meteor_armor_set_bonus_and_stats() {
        let stats = evaluate_equipment(armor_set(METEOR_HELMET, METEOR_SUIT, METEOR_LEGGINGS), &[]);

        assert_eq!(stats.armor_set_bonus, Some(ArmorSetBonus::Meteor));
        assert!(stats.has_armor_set(ArmorSetBonus::Meteor));
        assert_eq!(stats.defense, 16);
        assert!(stats.meteor_space_gun_free);
        assert_multiplier(stats.magic_damage_multiplier, 1.21);
        assert_multiplier(stats.melee_damage_multiplier, 1.0);
    }

    #[test]
    fn molten_armor_set_bonus_and_stats() {
        let stats = evaluate_equipment(
            armor_set(MOLTEN_HELMET, MOLTEN_BREASTPLATE, MOLTEN_GREAVES),
            &[],
        );

        assert_eq!(stats.armor_set_bonus, Some(ArmorSetBonus::Molten));
        assert_eq!(stats.defense, 28);
        assert_multiplier(stats.melee_damage_multiplier, 1.17);
        assert!(stats.melee_damage_multiplier > stats.magic_damage_multiplier);
    }

    #[test]
    fn hallowed_armor_set_variants_activate_holy_protection() {
        let melee = evaluate_equipment(
            armor_set(HALLOWED_MASK, HALLOWED_PLATE_MAIL, HALLOWED_GREAVES),
            &[],
        );
        assert_eq!(melee.armor_set_bonus, Some(ArmorSetBonus::Hallowed));
        assert!(melee.holy_protection);
        assert_eq!(melee.defense, 35);
        assert_multiplier(melee.melee_damage_multiplier, 1.10);

        let ranged = evaluate_equipment(
            armor_set(HALLOWED_HELMET, HALLOWED_PLATE_MAIL, HALLOWED_GREAVES),
            &[],
        );
        assert_eq!(ranged.armor_set_bonus, Some(ArmorSetBonus::Hallowed));
        assert!(ranged.holy_protection);
        assert_multiplier(ranged.ranged_damage_multiplier, 1.10);
        assert_eq!(ranged.ranged_crit_bonus, 5);

        let magic = evaluate_equipment(
            armor_set(HALLOWED_HEADGEAR, HALLOWED_PLATE_MAIL, HALLOWED_GREAVES),
            &[],
        );
        assert_eq!(magic.armor_set_bonus, Some(ArmorSetBonus::Hallowed));
        assert_multiplier(magic.magic_damage_multiplier, 1.10);

        let summon = evaluate_equipment(
            armor_set(HALLOWED_HOOD, HALLOWED_PLATE_MAIL, HALLOWED_GREAVES),
            &[],
        );
        assert_eq!(summon.armor_set_bonus, Some(ArmorSetBonus::Hallowed));
        assert_multiplier(summon.summon_damage_multiplier, 1.10);
        assert_eq!(summon.minion_slots_bonus, 1);
    }

    #[test]
    fn solar_armor_set_bonus_and_stats() {
        let stats = evaluate_equipment(
            armor_set(
                SOLAR_FLARE_HELMET,
                SOLAR_FLARE_BREASTPLATE,
                SOLAR_FLARE_LEGGINGS,
            ),
            &[],
        );

        assert_eq!(stats.armor_set_bonus, Some(ArmorSetBonus::Solar));
        assert_eq!(stats.defense, 78);
        assert!(stats.solar_blaze);
        assert_eq!(stats.damage_reduction_percent, 30);
        assert_eq!(stats.dash, DashKind::SolarFlare);
        assert_multiplier(stats.melee_damage_multiplier, 1.22);
        assert_eq!(stats.melee_crit_bonus, 10);
    }

    #[test]
    fn stardust_armor_set_bonus_and_stats() {
        let stats = evaluate_equipment(
            armor_set(STARDUST_HELMET, STARDUST_PLATE, STARDUST_LEGGINGS),
            &[],
        );

        assert_eq!(stats.armor_set_bonus, Some(ArmorSetBonus::Stardust));
        assert_eq!(stats.defense, 62);
        assert!(stats.stardust_guardian);
        assert_eq!(stats.minion_slots_bonus, 2);
        assert_multiplier(stats.summon_damage_multiplier, 1.66);
    }

    #[test]
    fn partial_armor_has_piece_stats_without_set_bonus() {
        let stats = evaluate_equipment(
            [Some(item(METEOR_HELMET)), None, Some(item(METEOR_LEGGINGS))],
            &[],
        );
        assert_eq!(stats.armor_set_bonus, None);
        assert_eq!(stats.defense, 10);
        assert!(!stats.meteor_space_gun_free);
        assert_multiplier(stats.magic_damage_multiplier, 1.14);
    }

    #[test]
    fn jump_balloons_and_accessories_aggregate() {
        let accessories = [
            Some(item(CLOUD_IN_A_BOTTLE)),
            Some(item(BUNDLE_OF_BALLOONS)),
            Some(item(SHINY_RED_BALLOON)),
            Some(item(ANKH_SHIELD)),
            Some(item(SHIELD_OF_CTHULHU)),
            Some(item(BRAIN_OF_CONFUSION)),
            Some(item(CELESTIAL_SHELL)),
            Some(item(MANA_FLOWER)),
            Some(item(PHILOSOPHERS_STONE)),
            Some(item(CHARM_OF_MYTHS)),
            Some(item(WARRIOR_EMBLEM)),
            Some(item(RANGER_EMBLEM)),
            Some(item(SORCERER_EMBLEM)),
            Some(item(SUMMONER_EMBLEM)),
        ];
        let stats = evaluate_equipment([None, None, None], &accessories);

        assert_eq!(stats.extra_jumps, 4);
        assert_eq!(stats.jump_height_bonus_percent, 90);
        assert!(stats.has_double_jump());
        assert!(stats.knockback_immune);
        assert!(stats.fire_block_immune);
        assert!(stats.debuff_immune);
        assert_eq!(stats.defense, 4 + 2 + 4);
        assert_eq!(stats.dash, DashKind::ShieldOfCthulhu);
        assert_eq!(stats.dodge_chance_percent, 17);
        assert!(stats.confusion_on_damage);
        assert!(stats.water_breathing);
        assert!(stats.werewolf);
        assert!(stats.auto_use_mana_potions);
        assert_eq!(stats.life_regen_bonus, 2);
        assert_eq!(stats.potion_sickness_reduction_percent, 25);
        assert_multiplier(stats.potion_cooldown_multiplier, 0.75);
        assert_multiplier(stats.mana_cost_multiplier, 0.92);
        assert_multiplier(stats.melee_damage_multiplier, 1.25);
        assert_multiplier(stats.ranged_damage_multiplier, 1.25);
        assert_multiplier(stats.magic_damage_multiplier, 1.25);
        assert_multiplier(stats.summon_damage_multiplier, 1.25);
        assert_eq!(stats.melee_crit_bonus, 2);
        assert_eq!(stats.ranged_crit_bonus, 2);
        assert_eq!(stats.magic_crit_bonus, 2);
        assert_eq!(stats.melee_speed_bonus_percent, 10);
    }

    #[test]
    fn healing_potion_sickness_gating_and_philosophers_stone_reduction() {
        let mut vitals = Vitals::new(400, 200);
        vitals.life = 100;
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();
        let ctx = ConsumableContext::default();

        let outcome = use_consumable_item(
            item(HEALING_POTION),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(outcome, ConsumableOutcome::Used);
        assert!(outcome.is_success());
        assert_eq!(vitals.life, 200);
        assert!(buffs.has_buff(buff(POTION_SICKNESS_RAW)));
        assert_eq!(
            buffs.remaining_ticks(buff(POTION_SICKNESS_RAW)),
            Some(POTION_SICKNESS_TICKS)
        );

        let blocked = use_consumable_item(
            item(GREATER_HEALING_POTION),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(blocked, ConsumableOutcome::OnCooldown);
        assert!(blocked.is_failure());
        assert_eq!(vitals.life, 200);
        assert_eq!(
            buffs.remaining_ticks(buff(POTION_SICKNESS_RAW)),
            Some(POTION_SICKNESS_TICKS)
        );

        // Philosopher's Stone reduces the resulting Potion Sickness by 25%.
        let mut stone_vitals = Vitals::new(400, 200);
        stone_vitals.life = 50;
        let mut stone_buffs = BuffSet::new();
        let stone_ctx = ConsumableContext {
            has_philosopher_stone: true,
            ..ConsumableContext::default()
        };
        let outcome = use_consumable_item(
            item(LESSER_HEALING_POTION),
            &mut stone_vitals,
            &mut stone_buffs,
            &mut upgrades,
            &stone_ctx,
        );
        assert_eq!(outcome, ConsumableOutcome::Used);
        assert_eq!(stone_vitals.life, 100);
        assert_eq!(
            stone_buffs.remaining_ticks(buff(POTION_SICKNESS_RAW)),
            Some(REDUCED_POTION_SICKNESS_TICKS)
        );
        assert_eq!(REDUCED_POTION_SICKNESS_TICKS, 2700);

        // Other potion tiers restore their verified amounts.
        let tiers = [
            (LESSER_HEALING_POTION, 50),
            (HEALING_POTION, 100),
            (GREATER_HEALING_POTION, 150),
            (SUPER_HEALING_POTION, 200),
        ];
        for (raw, amount) in tiers {
            let mut vitals = Vitals::new(500, 200);
            vitals.life = 100;
            let mut buffs = BuffSet::new();
            let mut upgrades = PermanentUpgrades::default();
            let outcome =
                use_consumable_item(item(raw), &mut vitals, &mut buffs, &mut upgrades, &ctx);
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert_eq!(vitals.life, 100 + amount);
        }
    }

    #[test]
    fn mana_potions_restore_verified_amounts_and_apply_sickness() {
        let ctx = ConsumableContext::default();
        let tiers = [
            (LESSER_MANA_POTION, 50),
            (MANA_POTION, 100),
            (GREATER_MANA_POTION, 200),
            (SUPER_MANA_POTION, 300),
        ];
        for (raw, amount) in tiers {
            let mut vitals = Vitals::new(500, 300);
            vitals.mana = 0;
            let mut buffs = BuffSet::new();
            let mut upgrades = PermanentUpgrades::default();
            let outcome =
                use_consumable_item(item(raw), &mut vitals, &mut buffs, &mut upgrades, &ctx);
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert_eq!(vitals.mana, amount.min(300));
            assert!(buffs.has_buff(buff(MANA_SICKNESS_RAW)));
            assert_eq!(
                buffs.remaining_ticks(buff(MANA_SICKNESS_RAW)),
                Some(MANA_SICKNESS_TICKS)
            );
        }
    }

    #[test]
    fn life_crystal_life_fruit_and_mana_crystal_caps() {
        let mut vitals = Vitals::new(100, 20);
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();
        let ctx = ConsumableContext::default();

        // Life Fruit cannot be eaten before reaching the 400-life crystal cap.
        let early = use_consumable_item(
            item(LIFE_FRUIT),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(early, ConsumableOutcome::NotReady);
        assert_eq!(upgrades.life_fruits, 0);
        assert_eq!(vitals.max_life, 100);

        // Life Crystals raise 100 -> 400 over 15 uses, then cap.
        for expected_uses in 1..=LIFE_CRYSTALS_MAX {
            let outcome = use_consumable_item(
                item(LIFE_CRYSTAL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ctx,
            );
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert_eq!(upgrades.life_crystals, expected_uses);
            assert_eq!(
                vitals.max_life,
                100 + expected_uses as i32 * LIFE_CRYSTAL_BONUS
            );
            assert_eq!(vitals.life, vitals.max_life);
        }
        assert_eq!(vitals.max_life, 400);
        assert_eq!(vitals.life, 400);

        let capped_crystal = use_consumable_item(
            item(LIFE_CRYSTAL),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(capped_crystal, ConsumableOutcome::AlreadyAtMaximum);
        assert_eq!(upgrades.life_crystals, LIFE_CRYSTALS_MAX);
        assert_eq!(vitals.max_life, 400);

        // Life Fruits raise 400 -> 500 over 20 uses, then cap.
        for expected_uses in 1..=LIFE_FRUITS_MAX {
            let outcome = use_consumable_item(
                item(LIFE_FRUIT),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ctx,
            );
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert_eq!(upgrades.life_fruits, expected_uses);
            assert_eq!(
                vitals.max_life,
                400 + expected_uses as i32 * LIFE_FRUIT_BONUS
            );
            assert_eq!(vitals.life, vitals.max_life);
        }
        assert_eq!(vitals.max_life, 500);
        assert_eq!(vitals.life, 500);

        let capped_fruit = use_consumable_item(
            item(LIFE_FRUIT),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(capped_fruit, ConsumableOutcome::AlreadyAtMaximum);
        assert_eq!(upgrades.life_fruits, LIFE_FRUITS_MAX);
        assert_eq!(vitals.max_life, 500);

        // Mana Crystals raise 20 -> 200 over 9 uses, then cap.
        for expected_uses in 1..=MANA_CRYSTALS_MAX {
            let outcome = use_consumable_item(
                item(MANA_CRYSTAL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ctx,
            );
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert_eq!(upgrades.mana_crystals, expected_uses);
            assert_eq!(
                vitals.max_mana,
                20 + expected_uses as i32 * MANA_CRYSTAL_BONUS
            );
            assert_eq!(vitals.mana, vitals.max_mana);
        }
        assert_eq!(vitals.max_mana, 200);
        assert_eq!(vitals.mana, 200);

        let capped_mana = use_consumable_item(
            item(MANA_CRYSTAL),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &ctx,
        );
        assert_eq!(capped_mana, ConsumableOutcome::AlreadyAtMaximum);
        assert_eq!(upgrades.mana_crystals, MANA_CRYSTALS_MAX);
        assert_eq!(vitals.max_mana, 200);

        assert_eq!(upgrades.max_life(), 500);
        assert_eq!(upgrades.max_mana(), 200);
        assert_eq!(upgrades.max_life_bonus(), 400);
        assert_eq!(upgrades.max_mana_bonus(), 180);
    }

    #[test]
    fn other_permanent_upgrades_are_one_time() {
        let mut vitals = Vitals::new(500, 200);
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();
        let ctx = ConsumableContext::default();

        let one_time = [
            DEMON_HEART,
            ARTISAN_LOAF,
            VITAL_CRYSTAL,
            AEGIS_FRUIT,
            ARCANE_CRYSTAL,
            AMBROSIA,
            GALAXY_PEARL,
        ];
        for raw in one_time {
            let first =
                use_consumable_item(item(raw), &mut vitals, &mut buffs, &mut upgrades, &ctx);
            assert_eq!(first, ConsumableOutcome::Used);
            let second =
                use_consumable_item(item(raw), &mut vitals, &mut buffs, &mut upgrades, &ctx);
            assert_eq!(second, ConsumableOutcome::AlreadyAtMaximum);
        }

        assert!(upgrades.demon_heart);
        assert!(upgrades.artisan_loaf);
        assert!(upgrades.vital_crystal);
        assert!(upgrades.aegis_fruit);
        assert!(upgrades.arcane_crystal);
        assert!(upgrades.ambrosia);
        assert!(upgrades.galaxy_pearl);
        assert_eq!(upgrades.extra_accessory_slots(), 1);
        assert_eq!(upgrades.defense_bonus(), 4);
        assert_eq!(upgrades.life_regen_bonus(), 1);
        assert_eq!(upgrades.mana_regen_bonus(), 1);
        assert_eq!(upgrades.mining_speed_bonus_percent(), 10);
        assert!(upgrades.luck_bonus() > 0.07);

        upgrades.life_crystals = LIFE_CRYSTALS_MAX;
        upgrades.life_fruits = LIFE_FRUITS_MAX;
        upgrades.mana_crystals = MANA_CRYSTALS_MAX;
        let mut stats = PlayerEquipStats::default();
        upgrades.apply_to_stats(&mut stats);
        assert_eq!(stats.defense, 4);
        assert_eq!(stats.max_life_bonus, 400);
        assert_eq!(stats.max_mana_bonus, 180);
        assert_eq!(stats.life_regen_bonus, 1);
        assert_eq!(stats.mining_speed_bonus_percent, 10);
        assert!(stats.luck_bonus > 0.07);
    }

    #[test]
    fn suspicious_looking_eye_requires_night() {
        let mut vitals = Vitals::new(100, 20);
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();

        let day = ConsumableContext {
            is_day: true,
            ..ConsumableContext::default()
        };
        let outcome = use_consumable_item(
            item(SUSPICIOUS_LOOKING_EYE),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &day,
        );
        assert_eq!(outcome, ConsumableOutcome::WrongTime);
        assert!(outcome.is_failure());

        let night = ConsumableContext {
            is_day: false,
            ..ConsumableContext::default()
        };
        let outcome = use_consumable_item(
            item(SUSPICIOUS_LOOKING_EYE),
            &mut vitals,
            &mut buffs,
            &mut upgrades,
            &night,
        );
        assert_eq!(
            outcome,
            ConsumableOutcome::Summoned(BossSummon::EyeOfCthulhu)
        );
        assert!(outcome.is_success());
    }

    #[test]
    fn boss_summon_environment_validation() {
        let mut vitals = Vitals::new(100, 20);
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();
        let night_hardmode = ConsumableContext {
            is_day: false,
            hardmode: true,
            ..ConsumableContext::default()
        };

        // Slime Crown has no location, time, or Hardmode requirement.
        assert_eq!(
            use_consumable_item(
                item(SLIME_CROWN),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ConsumableContext::default(),
            ),
            ConsumableOutcome::Summoned(BossSummon::KingSlime)
        );

        // Biome-restricted pre-Hardmode summons.
        assert_eq!(
            use_consumable_item(
                item(WORM_FOOD),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ConsumableContext::default(),
            ),
            ConsumableOutcome::WrongBiome
        );
        let corruption = ConsumableContext {
            in_corruption: true,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(WORM_FOOD),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &corruption,
            ),
            ConsumableOutcome::Summoned(BossSummon::EaterOfWorlds)
        );

        let crimson = ConsumableContext {
            in_crimson: true,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(BLOODY_SPINE),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &crimson,
            ),
            ConsumableOutcome::Summoned(BossSummon::BrainOfCthulhu)
        );

        let jungle = ConsumableContext {
            in_jungle: true,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(ABEEMINATION),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &jungle,
            ),
            ConsumableOutcome::Summoned(BossSummon::QueenBee)
        );

        // Mechanical bosses require night and Hardmode.
        assert_eq!(
            use_consumable_item(
                item(MECHANICAL_EYE),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &night_hardmode,
            ),
            ConsumableOutcome::Summoned(BossSummon::TheTwins)
        );
        assert_eq!(
            use_consumable_item(
                item(MECHANICAL_WORM),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &night_hardmode,
            ),
            ConsumableOutcome::Summoned(BossSummon::TheDestroyer)
        );
        assert_eq!(
            use_consumable_item(
                item(MECHANICAL_SKULL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &night_hardmode,
            ),
            ConsumableOutcome::Summoned(BossSummon::SkeletronPrime)
        );
        let daytime_hardmode = ConsumableContext {
            is_day: true,
            hardmode: true,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(MECHANICAL_EYE),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &daytime_hardmode,
            ),
            ConsumableOutcome::WrongTime
        );
        let night = ConsumableContext {
            is_day: false,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(MECHANICAL_EYE),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &night,
            ),
            ConsumableOutcome::RequiresHardmode
        );

        // Lihzahrd Cell requires the temple and Hardmode.
        assert_eq!(
            use_consumable_item(
                item(LIHZAHRD_CELL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ConsumableContext {
                    is_day: false,
                    hardmode: true,
                    ..ConsumableContext::default()
                },
            ),
            ConsumableOutcome::RequiresTemple
        );
        let temple = ConsumableContext {
            in_temple: true,
            hardmode: true,
            ..ConsumableContext::default()
        };
        assert_eq!(
            use_consumable_item(
                item(LIHZAHRD_CELL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &temple,
            ),
            ConsumableOutcome::Summoned(BossSummon::Plantera)
        );

        // Celestial Sigil requires Hardmode.
        assert_eq!(
            use_consumable_item(
                item(CELESTIAL_SIGIL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ConsumableContext::default(),
            ),
            ConsumableOutcome::RequiresHardmode
        );
        assert_eq!(
            use_consumable_item(
                item(CELESTIAL_SIGIL),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &night_hardmode,
            ),
            ConsumableOutcome::Summoned(BossSummon::MoonLord)
        );
    }

    #[test]
    fn buff_potions_map_to_verified_buff_ids() {
        let mappings = [
            (IRONSKIN_POTION, IRONSKIN_BUFF_RAW, STAT_BUFF_TICKS),
            (SWIFTNESS_POTION, SWIFTNESS_BUFF_RAW, STAT_BUFF_TICKS),
            (REGENERATION_POTION, REGENERATION_BUFF_RAW, STAT_BUFF_TICKS),
            (ENDURANCE_POTION, ENDURANCE_BUFF_RAW, STAT_BUFF_TICKS),
            (WRATH_POTION, WRATH_BUFF_RAW, STAT_BUFF_TICKS),
            (RAGE_POTION, RAGE_BUFF_RAW, STAT_BUFF_TICKS),
            (LIFEFORCE_POTION, LIFEFORCE_BUFF_RAW, STAT_BUFF_TICKS),
            (FEATHERFALL_POTION, FEATHERFALL_BUFF_RAW, UTILITY_BUFF_TICKS),
            (
                GRAVITATION_POTION,
                GRAVITATION_BUFF_RAW,
                GRAVITATION_BUFF_TICKS,
            ),
            (SPELUNKER_POTION, SPELUNKER_BUFF_RAW, UTILITY_BUFF_TICKS),
            (SHINE_POTION, SHINE_BUFF_RAW, UTILITY_BUFF_TICKS),
            (NIGHT_OWL_POTION, NIGHT_OWL_BUFF_RAW, UTILITY_BUFF_TICKS),
            (
                WATER_WALKING_POTION,
                WATER_WALKING_BUFF_RAW,
                UTILITY_BUFF_TICKS,
            ),
            (
                OBSIDIAN_SKIN_POTION,
                OBSIDIAN_SKIN_BUFF_RAW,
                STAT_BUFF_TICKS,
            ),
        ];

        let mut vitals = Vitals::new(100, 20);
        let mut upgrades = PermanentUpgrades::default();
        let ctx = ConsumableContext::default();

        for (potion, raw_buff, duration) in mappings {
            let mut buffs = BuffSet::new();
            let outcome =
                use_consumable_item(item(potion), &mut vitals, &mut buffs, &mut upgrades, &ctx);
            assert_eq!(outcome, ConsumableOutcome::Used);
            assert!(buffs.has_buff(buff(raw_buff)));
            assert_eq!(buffs.remaining_ticks(buff(raw_buff)), Some(duration));
        }
    }

    #[test]
    fn unknown_item_is_not_consumable_and_buff_full_is_reported() {
        let mut vitals = Vitals::new(100, 20);
        let mut buffs = BuffSet::new();
        let mut upgrades = PermanentUpgrades::default();
        let ctx = ConsumableContext::default();

        assert_eq!(
            use_consumable_item(item(1), &mut vitals, &mut buffs, &mut upgrades, &ctx,),
            ConsumableOutcome::NotConsumable
        );

        // Fill all buff slots, then verify a new buff potion does not consume.
        for index in 0..crate::combat::MAX_BUFF_SLOTS {
            assert!(buffs.add(buff(200 + index as u16), 30));
        }
        assert_eq!(buffs.len(), crate::combat::MAX_BUFF_SLOTS);
        assert_eq!(
            use_consumable_item(
                item(IRONSKIN_POTION),
                &mut vitals,
                &mut buffs,
                &mut upgrades,
                &ctx,
            ),
            ConsumableOutcome::BuffsFull
        );
        assert!(!buffs.has_buff(buff(IRONSKIN_BUFF_RAW)));
    }
}
