//! Hit resolution, damage, buffs, and cooldowns.
//!
//! The formulas here are deterministic ports of Terraria 1.4.6.2 combat
//! concepts: callers supply the variance and critical rolls explicitly so a
//! tick can be replayed from recorded inputs. All tick rates use 60 ticks per
//! second.

use tr_core::{BuffId, Vec2};

/// Maximum fraction by which a hit's base damage can vary in either direction.
pub const MAX_DAMAGE_VARIANCE: f32 = 0.15;
/// Every successful hit deals at least this much damage before critical and
/// damage-reduction multipliers.
pub const MIN_HIT_DAMAGE: i32 = 1;
/// Critical hits double damage.
pub const CRIT_MULTIPLIER: i32 = 2;
/// Invulnerability ticks granted to a player after a successful hit.
pub const PLAYER_HURT_IMMUNITY_TICKS: u16 = 40;
/// Invulnerability ticks granted to an NPC after a successful hit.
pub const NPC_HURT_IMMUNITY_TICKS: u16 = 10;

/// Maximum active buffs carried by one entity.
pub const MAX_BUFF_SLOTS: usize = 22;

/// Terraria's world difficulty modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DifficultyMode {
    /// Classic mode (0.5 defense effectiveness for players).
    #[default]
    Classic = 0,
    /// Expert mode (0.75 defense effectiveness for players).
    Expert = 1,
    /// Master mode (1.0 defense effectiveness for players).
    Master = 2,
    /// Journey mode's default Classic-equivalent defense effectiveness.
    Journey = 3,
}

impl DifficultyMode {
    /// Defense effectiveness multiplier for a defender.
    ///
    /// Players use 0.5 in Classic and Journey, 0.75 in Expert, and 1.0 in
    /// Master. NPCs always use 0.5 regardless of world difficulty.
    pub const fn defense_effectiveness(self, is_player: bool) -> f32 {
        if !is_player {
            return 0.5;
        }
        match self {
            Self::Classic | Self::Journey => 0.5,
            Self::Expert => 0.75,
            Self::Master => 1.0,
        }
    }

    /// Alias for [`Self::defense_effectiveness`].
    pub const fn defense_multiplier(self, is_player: bool) -> f32 {
        self.defense_effectiveness(is_player)
    }
}

/// The damage category of a hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DamageClass {
    /// Unclassified or environmental damage.
    #[default]
    Generic = 0,
    /// Melee weapon damage.
    Melee = 1,
    /// Ranged weapon damage.
    Ranged = 2,
    /// Magic weapon damage.
    Magic = 3,
    /// Summon or sentry damage.
    Summon = 4,
}

/// Explicit inputs for one hit resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitRequest {
    /// Damage before variance, defense, critical, and reduction effects.
    pub base_damage: i32,
    /// Base knockback strength in pixels per tick before resistance.
    pub knockback: f32,
    /// Critical hit chance in percent. Values of 100 or more always crit.
    pub crit_chance_pct: u8,
    /// Defense ignored by this hit.
    pub armor_penetration: i32,
    /// Damage category of the hit.
    pub damage_class: DamageClass,
    /// Horizontal hit direction: negative hits left, positive hits right.
    pub hit_direction: i8,
    /// Deterministic variance roll in `-0.15..=0.15`; out-of-range values are clamped.
    pub variance_roll: f32,
    /// Deterministic critical roll in `0..100`, compared against
    /// `crit_chance_pct` as `crit_roll < crit_chance_pct`.
    pub crit_roll: u8,
}

/// Defensive statistics for an entity receiving a hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefenderStats {
    /// Defense stat before armor penetration and difficulty scaling.
    pub defense: i32,
    /// Fractional damage reduction in `0.0..=1.0` applied after critical hits.
    pub damage_reduction: f32,
    /// Fractional knockback resistance in `0.0..=1.0`.
    pub knockback_resist: f32,
    /// Whether the defender is a player rather than an NPC.
    pub is_player: bool,
    /// World difficulty used for player defense scaling.
    pub difficulty: DifficultyMode,
    /// Remaining invulnerability ticks. Any positive value skips the hit.
    pub immune_ticks: u16,
}

/// The deterministic result of one resolved hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitResult {
    /// Final integer damage dealt.
    pub final_damage: i32,
    /// Whether the hit was a critical hit.
    pub is_crit: bool,
    /// Knockback velocity after direction and resistance scaling.
    pub knockback_velocity: Vec2,
    /// Invulnerability ticks that should be granted to the defender.
    pub granted_immune_ticks: u16,
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Resolve a hit against a defender, or return `None` while the defender is
/// still immune.
///
/// The order matches Terraria's combat pipeline:
/// 1. Apply the supplied +/-15% damage variance roll and round to an integer.
/// 2. Subtract effective defense after armor penetration, scaled by defender
///    type and difficulty, flooring the result.
/// 3. Clamp damage to the minimum of 1.
/// 4. Double damage on a critical hit.
/// 5. Apply fractional damage reduction, flooring and preserving the minimum 1.
/// 6. Scale horizontal knockback by `1 - knockback_resist`.
pub fn resolve_hit(req: HitRequest, defender: DefenderStats) -> Option<HitResult> {
    if defender.immune_ticks > 0 {
        return None;
    }

    let variance_roll = if req.variance_roll.is_finite() {
        req.variance_roll
            .clamp(-MAX_DAMAGE_VARIANCE, MAX_DAMAGE_VARIANCE)
    } else {
        0.0
    };
    // The scaled value is non-negative, so adding 0.5 before the truncating
    // cast matches round-half-away-from-zero without requiring std math.
    let varied_damage = (req.base_damage.max(0) as f32 * (1.0 + variance_roll) + 0.5) as i32;

    let effective_defense = (i64::from(defender.defense) - i64::from(req.armor_penetration)).max(0);
    let defense_multiplier = defender
        .difficulty
        .defense_effectiveness(defender.is_player);
    let defense_reduction = effective_defense as f32 * defense_multiplier;
    let after_defense = ((varied_damage as f32) - defense_reduction) as i32;
    let after_floor = after_defense.max(MIN_HIT_DAMAGE);

    let is_crit = req.crit_chance_pct >= 100 || req.crit_roll < req.crit_chance_pct;
    let after_crit = if is_crit {
        after_floor.saturating_mul(CRIT_MULTIPLIER)
    } else {
        after_floor
    };

    let damage_reduction = clamp_unit(defender.damage_reduction);
    let reduced = ((after_crit as f32) * (1.0 - damage_reduction)) as i32;
    let final_damage = reduced.max(MIN_HIT_DAMAGE);

    let knockback = if req.knockback.is_finite() {
        req.knockback.max(0.0)
    } else {
        0.0
    };
    let direction = f32::from(req.hit_direction.signum());
    let resistance = clamp_unit(defender.knockback_resist);
    let knockback_velocity = Vec2::new(knockback * direction * (1.0 - resistance), 0.0);

    let granted_immune_ticks = if defender.is_player {
        PLAYER_HURT_IMMUNITY_TICKS
    } else {
        NPC_HURT_IMMUNITY_TICKS
    };

    Some(HitResult {
        final_damage,
        is_crit,
        knockback_velocity,
        granted_immune_ticks,
    })
}

/// One active buff and its remaining duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActiveBuff {
    /// Buff catalog identifier.
    pub id: BuffId,
    /// Remaining duration in simulation ticks. Active buffs always have at
    /// least one tick remaining.
    pub remaining_ticks: u32,
}

/// Fixed-capacity active buff collection with at most [`MAX_BUFF_SLOTS`]
/// entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuffSet {
    slots: [Option<ActiveBuff>; MAX_BUFF_SLOTS],
}

impl Default for BuffSet {
    fn default() -> Self {
        Self::new()
    }
}

impl BuffSet {
    /// Construct an empty buff set.
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_BUFF_SLOTS],
        }
    }

    /// Number of active buffs.
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// Whether no buffs are active.
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Iterate active buffs in deterministic slot order.
    pub fn iter(&self) -> impl Iterator<Item = &ActiveBuff> + '_ {
        self.slots.iter().flatten()
    }

    /// Add a buff or refresh it without shortening its remaining duration.
    ///
    /// A zero duration removes any existing instance and returns `false`.
    /// Returns `true` when the buff is active after this call and `false` when
    /// a new buff could not be added because all slots are occupied.
    pub fn add(&mut self, id: BuffId, remaining_ticks: u32) -> bool {
        if remaining_ticks == 0 {
            self.remove(id);
            return false;
        }

        let mut free_slot = None;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            match slot {
                Some(active) if active.id == id => {
                    if remaining_ticks > active.remaining_ticks {
                        active.remaining_ticks = remaining_ticks;
                    }
                    return true;
                }
                None if free_slot.is_none() => free_slot = Some(index),
                _ => {}
            }
        }

        if let Some(index) = free_slot {
            self.slots[index] = Some(ActiveBuff {
                id,
                remaining_ticks,
            });
            true
        } else {
            false
        }
    }

    /// Alias for [`Self::add`] emphasizing buff refresh semantics.
    pub fn refresh(&mut self, id: BuffId, remaining_ticks: u32) -> bool {
        self.add(id, remaining_ticks)
    }

    /// Remove an active buff, returning whether it was present.
    pub fn remove(&mut self, id: BuffId) -> bool {
        for slot in &mut self.slots {
            let matches = slot.as_ref().is_some_and(|active| active.id == id);
            if matches {
                *slot = None;
                return true;
            }
        }
        false
    }

    /// Whether a buff is active.
    pub fn has_buff(&self, id: BuffId) -> bool {
        self.slots.iter().flatten().any(|active| active.id == id)
    }

    /// Remaining duration for a buff, if active.
    pub fn remaining_ticks(&self, id: BuffId) -> Option<u32> {
        self.slots
            .iter()
            .flatten()
            .find(|active| active.id == id)
            .map(|active| active.remaining_ticks)
    }

    /// Advance all buff timers by one tick and remove expired buffs.
    pub fn tick_all(&mut self) {
        self.advance(1);
    }

    /// Advance all buff timers by `ticks` and remove expired buffs.
    pub fn advance(&mut self, ticks: u32) {
        if ticks == 0 {
            return;
        }
        for slot in &mut self.slots {
            let expired = match slot {
                Some(active) if active.remaining_ticks <= ticks => true,
                Some(active) => {
                    active.remaining_ticks -= ticks;
                    false
                }
                None => false,
            };
            if expired {
                *slot = None;
            }
        }
    }
}

/// Life and mana pools plus their deterministic regeneration counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vitals {
    /// Current health.
    pub life: i32,
    /// Maximum health.
    pub max_life: i32,
    /// Current mana.
    pub mana: i32,
    /// Maximum mana.
    pub max_mana: i32,
    /// Accumulator in tick-damage units shared by natural regeneration and
    /// damage-over-time progress.
    pub life_regen_counter: i32,
    /// Remaining ticks before mana regeneration resumes after spell use.
    pub mana_regen_delay: i32,
    /// Accumulator toward the next restored mana point.
    pub mana_regen_counter: i32,
}

/// Ticks for a full standing health-regeneration point.
pub const LIFE_REGEN_INTERVAL_STANDING: i32 = 120;
/// Ticks for a full moving health-regeneration point.
pub const LIFE_REGEN_INTERVAL_MOVING: i32 = 240;
/// Delay in ticks before mana regeneration resumes after mana use.
pub const MANA_REGEN_DELAY_TICKS: i32 = 60;
/// Ticks of regeneration progress required to restore one mana point.
pub const MANA_REGEN_INTERVAL_TICKS: i32 = 30;
/// Simulation tick rate.
pub const TICKS_PER_SECOND: i32 = 60;

/// Raw 1.4.6.2 buff ID for `Poisoned` (2 damage per second).
pub const POISONED_BUFF_ID: u16 = 20;
/// Raw 1.4.6.2 buff ID for `On Fire` (4 damage per second).
pub const ON_FIRE_BUFF_ID: u16 = 24;
/// Raw 1.4.6.2 buff ID for `Cursed Inferno` (12 damage per second).
pub const CURSED_INFERNO_BUFF_ID: u16 = 39;
/// Raw 1.4.6.2 buff ID for `Venom` (10 damage per second).
pub const VENOM_BUFF_ID: u16 = 70;

/// `Poisoned` damage per second, expressed as tick progress units.
const POISONED_DPS: i32 = 2;
/// `On Fire` damage per second.
const ON_FIRE_DPS: i32 = 4;
/// `Cursed Inferno` damage per second.
const CURSED_INFERNO_DPS: i32 = 12;
/// `Venom` damage per second.
const VENOM_DPS: i32 = 10;

fn has_raw_buff(buffs: &BuffSet, raw_id: u16) -> bool {
    buffs.iter().any(|active| active.id.get() == raw_id)
}

impl Vitals {
    /// Construct full life and mana pools with empty regeneration counters.
    pub const fn new(max_life: i32, max_mana: i32) -> Self {
        Self {
            life: max_life,
            max_life,
            mana: max_mana,
            max_mana,
            life_regen_counter: 0,
            mana_regen_delay: 0,
            mana_regen_counter: 0,
        }
    }

    /// Reset the mana regeneration delay after spending mana.
    pub fn on_mana_used(&mut self) {
        self.mana_regen_delay = MANA_REGEN_DELAY_TICKS;
        self.mana_regen_counter = 0;
    }

    /// Advance life, damage-over-time, and mana regeneration by one tick.
    ///
    /// While any supported damage-over-time buff is active, natural life
    /// regeneration is suppressed and its combined damage rate accumulates
    /// into one point of damage per 60 progress units. This models Poisoned
    /// (2/s), On Fire (4/s), Cursed Inferno (12/s), and Venom (10/s) with
    /// deterministic integer arithmetic. Without a damage-over-time buff,
    /// standing regenerates one life every 120 ticks and moving regenerates
    /// one life every 240 ticks, clamped to `max_life`.
    ///
    /// Mana regeneration first decrements `mana_regen_delay`; once it reaches
    /// zero, `mana_regen_counter` advances and restores one mana point per
    /// [`MANA_REGEN_INTERVAL_TICKS`] progress ticks, clamped to `max_mana`.
    pub fn step_regen(&mut self, moving: bool, buffs: &BuffSet) {
        let dot_dps = if has_raw_buff(buffs, POISONED_BUFF_ID) {
            POISONED_DPS
        } else {
            0
        } + if has_raw_buff(buffs, ON_FIRE_BUFF_ID) {
            ON_FIRE_DPS
        } else {
            0
        } + if has_raw_buff(buffs, CURSED_INFERNO_BUFF_ID) {
            CURSED_INFERNO_DPS
        } else {
            0
        } + if has_raw_buff(buffs, VENOM_BUFF_ID) {
            VENOM_DPS
        } else {
            0
        };

        let max_life = self.max_life.max(0);
        if dot_dps > 0 {
            let progress = self.life_regen_counter.max(0).saturating_add(dot_dps);
            let damage = progress / TICKS_PER_SECOND;
            self.life_regen_counter = progress % TICKS_PER_SECOND;
            if damage > 0 {
                self.life = self.life.saturating_sub(damage).max(0);
            }
        } else if self.life < max_life {
            let interval = if moving {
                LIFE_REGEN_INTERVAL_MOVING
            } else {
                LIFE_REGEN_INTERVAL_STANDING
            };
            self.life_regen_counter = self.life_regen_counter.max(0).saturating_add(1);
            if self.life_regen_counter >= interval {
                self.life_regen_counter -= interval;
                self.life = (self.life + 1).min(max_life);
            }
        } else {
            self.life_regen_counter = 0;
        }

        if self.mana_regen_delay > 0 {
            self.mana_regen_delay -= 1;
        } else {
            self.mana_regen_delay = 0;
        }

        let max_mana = self.max_mana.max(0);
        if self.mana_regen_delay == 0 && self.mana < max_mana {
            self.mana_regen_counter = self.mana_regen_counter.max(0).saturating_add(1);
            if self.mana_regen_counter >= MANA_REGEN_INTERVAL_TICKS {
                self.mana_regen_counter -= MANA_REGEN_INTERVAL_TICKS;
                self.mana = (self.mana + 1).min(max_mana);
            }
        } else if self.mana >= max_mana {
            self.mana_regen_counter = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buff(raw_id: u16) -> BuffId {
        BuffId::new(raw_id).unwrap()
    }

    fn request(base_damage: i32) -> HitRequest {
        HitRequest {
            base_damage,
            knockback: 4.0,
            crit_chance_pct: 0,
            armor_penetration: 0,
            damage_class: DamageClass::Generic,
            hit_direction: 1,
            variance_roll: 0.0,
            crit_roll: 50,
        }
    }

    fn defender(difficulty: DifficultyMode, is_player: bool, defense: i32) -> DefenderStats {
        DefenderStats {
            defense,
            damage_reduction: 0.0,
            knockback_resist: 0.0,
            is_player,
            difficulty,
            immune_ticks: 0,
        }
    }

    fn damage_against(req: HitRequest, def: DefenderStats) -> HitResult {
        resolve_hit(req, def).unwrap()
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn difficulty_scales_player_defense_but_npc_defense_is_classic() {
        let classic = damage_against(request(100), defender(DifficultyMode::Classic, true, 20));
        assert_eq!(classic.final_damage, 90);

        let expert = damage_against(request(100), defender(DifficultyMode::Expert, true, 20));
        assert_eq!(expert.final_damage, 85);

        let master = damage_against(request(100), defender(DifficultyMode::Master, true, 20));
        assert_eq!(master.final_damage, 80);

        let journey = damage_against(request(100), defender(DifficultyMode::Journey, true, 20));
        assert_eq!(journey.final_damage, 90);

        for difficulty in [
            DifficultyMode::Classic,
            DifficultyMode::Expert,
            DifficultyMode::Master,
            DifficultyMode::Journey,
        ] {
            let npc = damage_against(request(100), defender(difficulty, false, 20));
            assert_eq!(npc.final_damage, 90);
            assert_close(difficulty.defense_effectiveness(false), 0.5);
        }
    }

    #[test]
    fn armor_penetration_reduces_effective_defense() {
        let mut req = request(100);
        let def = defender(DifficultyMode::Classic, true, 20);

        req.armor_penetration = 8;
        assert_eq!(damage_against(req, def).final_damage, 94);

        req.armor_penetration = 20;
        assert_eq!(damage_against(req, def).final_damage, 100);

        req.armor_penetration = 500;
        assert_eq!(damage_against(req, def).final_damage, 100);

        req.armor_penetration = -10;
        assert_eq!(damage_against(req, def).final_damage, 85);
    }

    #[test]
    fn variance_roll_scales_damage_and_clamps_to_fifteen_percent() {
        let def = defender(DifficultyMode::Classic, false, 0);

        let mut req = request(100);
        req.variance_roll = 0.15;
        assert_eq!(damage_against(req, def).final_damage, 115);

        req.variance_roll = -0.15;
        assert_eq!(damage_against(req, def).final_damage, 85);

        req.variance_roll = 0.5;
        assert_eq!(damage_against(req, def).final_damage, 115);

        req.variance_roll = -0.5;
        assert_eq!(damage_against(req, def).final_damage, 85);

        req.variance_roll = 0.0;
        req.base_damage = 10;
        req.variance_roll = 0.15;
        assert_eq!(damage_against(req, def).final_damage, 12);
    }

    #[test]
    fn critical_hits_double_damage_after_the_minimum_floor() {
        let def = defender(DifficultyMode::Master, false, 0);
        let mut req = request(50);
        req.crit_chance_pct = 100;
        req.crit_roll = 99;
        let crit = damage_against(req, def);
        assert!(crit.is_crit);
        assert_eq!(crit.final_damage, 100);

        // A roll at 100 still crits when the chance is 100%.
        req.crit_roll = 100;
        assert!(damage_against(req, def).is_crit);

        // Threshold is strict: rolls equal to or above the chance miss.
        req.crit_chance_pct = 50;
        req.crit_roll = 49;
        assert!(damage_against(req, def).is_crit);
        req.crit_roll = 50;
        let normal = damage_against(req, def);
        assert!(!normal.is_crit);
        assert_eq!(normal.final_damage, 50);

        req.crit_chance_pct = 0;
        req.crit_roll = 0;
        assert!(!damage_against(req, def).is_crit);

        // Minimum 1 damage is doubled to 2 by a critical hit.
        let mut tiny = request(1);
        tiny.crit_chance_pct = 100;
        tiny.crit_roll = 0;
        let heavily_armored = defender(DifficultyMode::Master, false, 500);
        let result = damage_against(tiny, heavily_armored);
        assert!(result.is_crit);
        assert_eq!(result.final_damage, 2);
    }

    #[test]
    fn minimum_damage_floor_is_one() {
        let mut req = request(5);
        let armored = defender(DifficultyMode::Master, false, 500);
        assert_eq!(damage_against(req, armored).final_damage, 1);

        req.base_damage = 0;
        assert_eq!(damage_against(req, armored).final_damage, 1);

        let reduced = request(50);
        let mut tough = defender(DifficultyMode::Master, false, 0);
        tough.damage_reduction = 0.99;
        assert_eq!(damage_against(reduced, tough).final_damage, 1);

        tough.damage_reduction = 2.0;
        assert_eq!(damage_against(reduced, tough).final_damage, 1);
    }

    #[test]
    fn damage_reduction_applies_after_critical_doubling() {
        let mut req = request(100);
        req.crit_chance_pct = 100;
        req.crit_roll = 0;
        let mut def = defender(DifficultyMode::Master, false, 0);
        def.damage_reduction = 0.25;
        let result = damage_against(req, def);
        assert!(result.is_crit);
        assert_eq!(result.final_damage, 150);

        req.crit_chance_pct = 0;
        def.damage_reduction = 0.5;
        assert_eq!(damage_against(req, def).final_damage, 50);

        // Negative reduction clamps to zero.
        def.damage_reduction = -0.5;
        assert_eq!(damage_against(req, def).final_damage, 100);
    }

    #[test]
    fn knockback_is_scaled_by_direction_and_resistance() {
        let req = HitRequest {
            knockback: 8.0,
            hit_direction: 1,
            ..request(10)
        };
        let mut def = defender(DifficultyMode::Classic, false, 0);
        def.knockback_resist = 0.5;
        let result = damage_against(req, def);
        assert_close(result.knockback_velocity.x, 4.0);
        assert_close(result.knockback_velocity.y, 0.0);

        let left = HitRequest {
            hit_direction: -1,
            ..req
        };
        assert_close(damage_against(left, def).knockback_velocity.x, -4.0);

        let center = HitRequest {
            hit_direction: 0,
            ..req
        };
        assert_close(damage_against(center, def).knockback_velocity.x, 0.0);

        // Resistance clamps to 0..=1.
        def.knockback_resist = 2.0;
        assert_close(damage_against(req, def).knockback_velocity.x, 0.0);
        def.knockback_resist = -1.0;
        assert_close(damage_against(req, def).knockback_velocity.x, 8.0);
        def.knockback_resist = 0.0;

        let negative_knockback = HitRequest {
            knockback: -8.0,
            ..req
        };
        assert_close(
            damage_against(negative_knockback, def).knockback_velocity.x,
            0.0,
        );
    }

    #[test]
    fn immune_ticks_skip_hit_and_successful_hits_grant_immunity() {
        let req = request(10);
        let mut player = defender(DifficultyMode::Classic, true, 0);
        player.immune_ticks = 1;
        assert_eq!(resolve_hit(req, player), None);

        player.immune_ticks = 0;
        let result = damage_against(req, player);
        assert_eq!(result.granted_immune_ticks, PLAYER_HURT_IMMUNITY_TICKS);
        assert!(result.granted_immune_ticks > 0);

        player.immune_ticks = result.granted_immune_ticks;
        assert_eq!(resolve_hit(req, player), None);

        let npc = defender(DifficultyMode::Classic, false, 0);
        let npc_result = damage_against(req, npc);
        assert_eq!(npc_result.granted_immune_ticks, NPC_HURT_IMMUNITY_TICKS);
        assert!(npc_result.granted_immune_ticks > 0);
    }

    #[test]
    fn buff_set_adds_refreshes_removes_and_expires() {
        let mut buffs = BuffSet::new();
        assert!(buffs.is_empty());
        let a = buff(1);
        let b = buff(2);

        assert!(buffs.add(a, 100));
        assert!(buffs.has_buff(a));
        assert_eq!(buffs.len(), 1);
        assert_eq!(buffs.remaining_ticks(a), Some(100));

        // Reapplication with a shorter duration never shortens the buff.
        assert!(buffs.add(a, 50));
        assert_eq!(buffs.remaining_ticks(a), Some(100));

        assert!(buffs.refresh(a, 150));
        assert_eq!(buffs.remaining_ticks(a), Some(150));

        assert!(buffs.add(b, 3));
        assert!(buffs.add(a, 2));
        assert_eq!(buffs.remaining_ticks(a), Some(150));

        buffs.tick_all();
        assert_eq!(buffs.remaining_ticks(b), Some(2));

        buffs.tick_all();
        assert_eq!(buffs.remaining_ticks(b), Some(1));

        buffs.tick_all();
        assert!(!buffs.has_buff(b));
        assert_eq!(buffs.remaining_ticks(b), None);
        assert_eq!(buffs.remaining_ticks(a), Some(147));

        assert!(buffs.remove(a));
        assert!(!buffs.remove(a));
        assert!(buffs.is_empty());

        // Zero-duration application removes an existing buff.
        assert!(buffs.add(a, 10));
        assert!(!buffs.add(a, 0));
        assert!(!buffs.has_buff(a));
    }

    #[test]
    fn buff_set_caps_at_twenty_two_slots() {
        let mut buffs = BuffSet::new();
        for index in 0..MAX_BUFF_SLOTS {
            let raw = u16::try_from(index + 1).unwrap();
            assert!(buffs.add(buff(raw), 10));
        }
        assert_eq!(buffs.len(), MAX_BUFF_SLOTS);

        let overflow = buff(u16::try_from(MAX_BUFF_SLOTS + 1).unwrap());
        assert!(!buffs.add(overflow, 10));
        assert!(!buffs.has_buff(overflow));

        // Existing slots can still be refreshed when the set is full.
        let first = buff(1);
        assert!(buffs.refresh(first, 50));
        assert_eq!(buffs.remaining_ticks(first), Some(50));

        // Removing one slot makes room for the overflow buff.
        assert!(buffs.remove(first));
        assert!(buffs.add(overflow, 10));
        assert_eq!(buffs.len(), MAX_BUFF_SLOTS);
    }

    #[test]
    fn standing_life_regeneration_is_faster_than_moving() {
        let empty = BuffSet::new();

        let mut standing = Vitals::new(100, 20);
        standing.life = 50;
        for _ in 0..LIFE_REGEN_INTERVAL_STANDING - 1 {
            standing.step_regen(false, &empty);
        }
        assert_eq!(standing.life, 50);
        standing.step_regen(false, &empty);
        assert_eq!(standing.life, 51);
        assert_eq!(standing.life_regen_counter, 0);

        let mut moving = Vitals::new(100, 20);
        moving.life = 50;
        for _ in 0..LIFE_REGEN_INTERVAL_MOVING - 1 {
            moving.step_regen(true, &empty);
        }
        assert_eq!(moving.life, 50);
        moving.step_regen(true, &empty);
        assert_eq!(moving.life, 51);
        assert_eq!(moving.life_regen_counter, 0);
    }

    #[test]
    fn life_regeneration_clamps_to_max_life() {
        let empty = BuffSet::new();
        let mut vitals = Vitals::new(100, 20);
        for _ in 0..500 {
            vitals.step_regen(false, &empty);
        }
        assert_eq!(vitals.life, 100);
        assert_eq!(vitals.life_regen_counter, 0);
    }

    #[test]
    fn damage_over_time_disables_natural_regen_and_deals_expected_damage() {
        let empty = BuffSet::new();

        let mut on_fire = BuffSet::new();
        assert!(on_fire.add(buff(ON_FIRE_BUFF_ID), 60));
        let mut vitals = Vitals::new(100, 20);
        vitals.life = 50;
        for _ in 0..60 {
            vitals.step_regen(false, &on_fire);
            on_fire.tick_all();
        }
        assert_eq!(vitals.life, 46); // 4 damage over one second
        assert!(!on_fire.has_buff(buff(ON_FIRE_BUFF_ID)));

        let mut poisoned = BuffSet::new();
        assert!(poisoned.add(buff(POISONED_BUFF_ID), 60));
        let mut vitals = Vitals::new(100, 20);
        vitals.life = 50;
        for _ in 0..60 {
            vitals.step_regen(false, &poisoned);
            poisoned.tick_all();
        }
        assert_eq!(vitals.life, 48); // 2 damage over one second
        assert!(!poisoned.has_buff(buff(POISONED_BUFF_ID)));

        let mut combined = BuffSet::new();
        assert!(combined.add(buff(ON_FIRE_BUFF_ID), 60));
        assert!(combined.add(buff(POISONED_BUFF_ID), 60));
        let mut vitals = Vitals::new(100, 20);
        vitals.life = 50;
        for _ in 0..60 {
            vitals.step_regen(false, &combined);
            combined.tick_all();
        }
        assert_eq!(vitals.life, 44); // 6 damage over one second

        // DoT cannot drive life below zero, and expiry restores regeneration.
        let mut short_burn = BuffSet::new();
        assert!(short_burn.add(buff(ON_FIRE_BUFF_ID), 30));
        let mut fragile = Vitals::new(100, 20);
        fragile.life = 3;
        for _ in 0..30 {
            fragile.step_regen(false, &short_burn);
            short_burn.tick_all();
        }
        assert_eq!(fragile.life, 1);
        for _ in 0..LIFE_REGEN_INTERVAL_STANDING {
            fragile.step_regen(false, &empty);
        }
        assert_eq!(fragile.life, 2);
    }

    #[test]
    fn mana_regeneration_honors_delay_counter_and_max() {
        let empty = BuffSet::new();
        let mut vitals = Vitals::new(100, 200);
        vitals.mana = 0;
        vitals.on_mana_used();

        for _ in 0..MANA_REGEN_DELAY_TICKS - 1 {
            vitals.step_regen(false, &empty);
        }
        assert_eq!(vitals.mana_regen_delay, 1);
        assert_eq!(vitals.mana_regen_counter, 0);
        assert_eq!(vitals.mana, 0);

        vitals.step_regen(false, &empty);
        assert_eq!(vitals.mana_regen_delay, 0);
        assert_eq!(vitals.mana_regen_counter, 1);
        assert_eq!(vitals.mana, 0);

        for _ in 0..MANA_REGEN_INTERVAL_TICKS - 1 {
            vitals.step_regen(false, &empty);
        }
        assert_eq!(vitals.mana, 1);
        assert_eq!(vitals.mana_regen_counter, 0);

        // At maximum mana the counter stays reset.
        vitals.mana = vitals.max_mana;
        vitals.mana_regen_counter = 12;
        vitals.step_regen(false, &empty);
        assert_eq!(vitals.mana, vitals.max_mana);
        assert_eq!(vitals.mana_regen_counter, 0);
    }
}
