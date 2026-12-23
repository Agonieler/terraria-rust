//! Terraria 1.4.6.2 Shimmer (Aether) item transmutation, decrafting, and
//! downward phasing state.
//!
//! Resolution follows vanilla priority: coin luck, explicit transmutation
//! rules (respecting progression gates), recipe decrafting, then unchanged.

use alloc::vec::Vec;
use tr_core::ItemId;

use crate::recipes::RecipeRegistry;

/// Per-coin luck granted when a Copper Coin is shimmered.
pub const COIN_LUCK_COPPER: f32 = 0.0002;
/// Per-coin luck granted when a Silver Coin is shimmered.
pub const COIN_LUCK_SILVER: f32 = 0.0005;
/// Per-coin luck granted when a Gold Coin is shimmered.
pub const COIN_LUCK_GOLD: f32 = 0.001;
/// Per-coin luck granted when a Platinum Coin is shimmered.
pub const COIN_LUCK_PLATINUM: f32 = 0.002;

const ITEM_COPPER_COIN: u16 = 71;
const ITEM_SILVER_COIN: u16 = 72;
const ITEM_GOLD_COIN: u16 = 73;
const ITEM_PLATINUM_COIN: u16 = 74;

const ORE_CHAIN: [u16; 16] = [
    3460, // Luminite Ore
    947,  // Chlorophyte Ore
    2220, // Titanium Ore
    1106, // Adamantite Ore
    2219, // Orichalcum Ore
    1105, // Mythril Ore
    2218, // Palladium Ore
    1104, // Cobalt Ore
    702,  // Platinum Ore
    13,   // Gold Ore
    701,  // Tungsten Ore
    14,   // Silver Ore
    700,  // Lead Ore
    11,   // Iron Ore
    699,  // Tin Ore
    12,   // Copper Ore
];

fn item(raw: u16) -> ItemId {
    ItemId::new(raw).expect("shimmer item ID must be within ITEM_COUNT")
}

/// One explicit Shimmer transmutation from `input` to `output`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShimmerRule {
    /// Item consumed by the transmutation.
    pub input: ItemId,
    /// Item produced by the transmutation.
    pub output: ItemId,
    /// Whether this rule requires a Hardmode world.
    pub requires_hardmode: bool,
    /// Whether this rule requires the Moon Lord to have been defeated.
    pub requires_moon_lord: bool,
}

impl ShimmerRule {
    /// Construct an unconditional transmutation rule.
    #[must_use]
    pub const fn new(input: ItemId, output: ItemId) -> Self {
        Self {
            input,
            output,
            requires_hardmode: false,
            requires_moon_lord: false,
        }
    }

    /// Require a Hardmode world for this rule.
    #[must_use]
    pub const fn requiring_hardmode(mut self) -> Self {
        self.requires_hardmode = true;
        self
    }

    /// Require the Moon Lord to have been defeated for this rule.
    #[must_use]
    pub const fn requiring_moon_lord(mut self) -> Self {
        self.requires_moon_lord = true;
        self
    }

    /// Whether the current world progression permits this rule.
    pub const fn is_available(self, hardmode: bool, moon_lord_downed: bool) -> bool {
        (!self.requires_hardmode || hardmode) && (!self.requires_moon_lord || moon_lord_downed)
    }
}

/// Result of shimmering an item stack.
#[derive(Clone, Debug, PartialEq)]
pub enum ShimmerOutcome {
    /// The stack transmuted into `count` copies of `output`.
    Transmuted {
        /// Item produced by the rule.
        output: ItemId,
        /// Number of items produced, matching the input stack size.
        count: u16,
    },
    /// The stack was broken down into crafting ingredients.
    Decrafted(Vec<(ItemId, u16)>),
    /// Coins were dissolved into a luck bonus.
    CoinLuckAdded(f32),
    /// No Shimmer conversion applies to the stack.
    Unchanged,
}

/// Ordered catalog of explicit Shimmer transmutation rules.
#[derive(Clone, Debug, Default)]
pub struct ShimmerTable {
    rules: Vec<ShimmerRule>,
}

impl ShimmerTable {
    /// Construct an empty Shimmer table.
    pub const fn new() -> Self {
        Self { rules: Vec::new() }
    }

    /// Vanilla 1.4.6.2 Shimmer transmutations, including the ore downgrade
    /// cycle ending at Copper Ore.
    pub fn vanilla_defaults() -> Self {
        let mut table = Self::new();

        // Crystals.
        table.insert(ShimmerRule::new(item(29), item(5337))); // Life -> Vital
        table.insert(ShimmerRule::new(item(109), item(5339))); // Mana -> Arcane
        table.insert(ShimmerRule::new(item(1291), item(5338))); // Life Fruit -> Aegis

        // Post-Moon Lord upgrades.
        table.insert(
            ShimmerRule::new(item(1326), item(5335))
                .requiring_hardmode()
                .requiring_moon_lord(), // Rod of Discord -> Rod of Harmony
        );
        table.insert(
            ShimmerRule::new(item(779), item(5134))
                .requiring_hardmode()
                .requiring_moon_lord(), // Clentaminator -> Terraformer
        );

        // Torches.
        table.insert(ShimmerRule::new(item(8), item(5353))); // Torch -> Aether Torch

        // Ore downgrade cycle.
        for pair in ORE_CHAIN.windows(2) {
            table.insert(ShimmerRule::new(item(pair[0]), item(pair[1])));
        }

        table
    }

    /// Insert or replace the rule for a given input item.
    pub fn insert(&mut self, rule: ShimmerRule) {
        if let Some(existing) = self
            .rules
            .iter_mut()
            .find(|existing| existing.input == rule.input)
        {
            *existing = rule;
        } else {
            self.rules.push(rule);
        }
    }

    /// All registered rules in insertion order.
    pub fn rules(&self) -> &[ShimmerRule] {
        &self.rules
    }

    /// Number of registered rules.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether the table has no rules.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Look up an applicable rule for `input` under the current progression.
    pub fn rule_for(
        &self,
        input: ItemId,
        hardmode: bool,
        moon_lord_downed: bool,
    ) -> Option<ShimmerRule> {
        self.rules
            .iter()
            .copied()
            .find(|rule| rule.input == input && rule.is_available(hardmode, moon_lord_downed))
    }
}

fn coin_luck_per_coin(item: ItemId) -> Option<f32> {
    match item.get() {
        ITEM_COPPER_COIN => Some(COIN_LUCK_COPPER),
        ITEM_SILVER_COIN => Some(COIN_LUCK_SILVER),
        ITEM_GOLD_COIN => Some(COIN_LUCK_GOLD),
        ITEM_PLATINUM_COIN => Some(COIN_LUCK_PLATINUM),
        _ => None,
    }
}

fn decraft_from_recipes(item: ItemId, count: u16, recipes: &RecipeRegistry) -> ShimmerOutcome {
    for recipe in recipes.recipes() {
        if recipe.output_item != item || recipe.output_count == 0 || recipe.ingredients.is_empty() {
            continue;
        }
        let craft_multiples = count / recipe.output_count;
        if craft_multiples == 0 {
            continue;
        }

        let mut outputs: Vec<(ItemId, u16)> = Vec::new();
        for ingredient in &recipe.ingredients {
            let amount = ingredient.count.saturating_mul(craft_multiples);
            if amount == 0 {
                continue;
            }
            if let Some(existing) = outputs
                .iter_mut()
                .find(|(existing_id, _)| *existing_id == ingredient.item_id)
            {
                existing.1 = existing.1.saturating_add(amount);
            } else {
                outputs.push((ingredient.item_id, amount));
            }
        }

        if !outputs.is_empty() {
            return ShimmerOutcome::Decrafted(outputs);
        }
    }
    ShimmerOutcome::Unchanged
}

/// Resolve shimmering `count` copies of `item`.
///
/// Priority is coin luck, then an available explicit rule from `table`, then
/// recipe decrafting from `recipes` scaled by whole craft multiples.
pub fn resolve_item_shimmer(
    item: ItemId,
    count: u16,
    hardmode: bool,
    moon_lord_downed: bool,
    table: &ShimmerTable,
    recipes: &RecipeRegistry,
) -> ShimmerOutcome {
    if count == 0 {
        return ShimmerOutcome::Unchanged;
    }

    if let Some(per_coin) = coin_luck_per_coin(item) {
        return ShimmerOutcome::CoinLuckAdded(per_coin * f32::from(count));
    }

    if let Some(rule) = table.rule_for(item, hardmode, moon_lord_downed) {
        return ShimmerOutcome::Transmuted {
            output: rule.output,
            count,
        };
    }

    decraft_from_recipes(item, count, recipes)
}

/// Downward phasing state for players or NPCs submerged in Shimmer.
///
/// While phasing, the entity passes through solid tiles on successive ticks
/// until it reaches an open air pocket, the timer expires, or phasing is
/// cancelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShimmerPhasingState {
    /// Whether the entity is currently phasing through solid tiles.
    pub phasing: bool,
    /// Remaining phasing ticks before the effect ends automatically.
    pub ticks_remaining: u16,
}

impl ShimmerPhasingState {
    /// Default phasing duration in ticks (10 seconds at 60 Hz).
    pub const DEFAULT_DURATION_TICKS: u16 = 600;

    /// Construct an idle, non-phasing state.
    pub const fn idle() -> Self {
        Self {
            phasing: false,
            ticks_remaining: 0,
        }
    }

    /// Construct a state, normalizing inconsistent combinations to idle.
    pub const fn new(phasing: bool, ticks_remaining: u16) -> Self {
        if phasing && ticks_remaining > 0 {
            Self {
                phasing: true,
                ticks_remaining,
            }
        } else {
            Self::idle()
        }
    }

    /// Attempt to begin phasing for `ticks` ticks.
    ///
    /// Returns `true` if phasing started. Zero durations and already-phasing
    /// states are left unchanged.
    pub fn enter(&mut self, ticks: u16) -> bool {
        if self.phasing || ticks == 0 {
            return false;
        }
        self.phasing = true;
        self.ticks_remaining = ticks;
        true
    }

    /// Begin phasing with [`Self::DEFAULT_DURATION_TICKS`].
    pub fn enter_default(&mut self) -> bool {
        self.enter(Self::DEFAULT_DURATION_TICKS)
    }

    /// Cancel phasing immediately.
    pub fn exit(&mut self) {
        self.phasing = false;
        self.ticks_remaining = 0;
    }

    /// Advance phasing by one tick.
    ///
    /// `reached_open_air` is true when the entity has entered a non-solid open
    /// air pocket below the solid tiles. Reaching open air exits phasing
    /// immediately. Returns whether phasing remains active after this tick.
    pub fn tick(&mut self, reached_open_air: bool) -> bool {
        if !self.phasing {
            self.ticks_remaining = 0;
            return false;
        }
        if reached_open_air {
            self.exit();
            return false;
        }
        self.ticks_remaining = self.ticks_remaining.saturating_sub(1);
        if self.ticks_remaining == 0 {
            self.phasing = false;
        }
        self.phasing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::{Ingredient, Recipe};
    use alloc::vec;

    fn resolve(
        raw: u16,
        count: u16,
        hardmode: bool,
        moon_lord: bool,
        table: &ShimmerTable,
        recipes: &RecipeRegistry,
    ) -> ShimmerOutcome {
        resolve_item_shimmer(item(raw), count, hardmode, moon_lord, table, recipes)
    }

    fn transmuted(raw: u16, count: u16) -> ShimmerOutcome {
        ShimmerOutcome::Transmuted {
            output: item(raw),
            count,
        }
    }

    fn coin_luck(raw: u16, count: u16) -> f32 {
        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::new();
        match resolve(raw, count, false, false, &table, &recipes) {
            ShimmerOutcome::CoinLuckAdded(luck) => luck,
            other => panic!("expected CoinLuckAdded, got {other:?}"),
        }
    }

    #[test]
    fn moon_lord_rules_are_progression_gated() {
        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::new();
        for (input, output) in [(1326, 5335), (779, 5134)] {
            for (hardmode, moon_lord) in [(false, false), (true, false), (false, true)] {
                assert_eq!(
                    resolve(input, 1, hardmode, moon_lord, &table, &recipes),
                    ShimmerOutcome::Unchanged
                );
            }
            assert_eq!(
                resolve(input, 2, true, true, &table, &recipes),
                transmuted(output, 2)
            );
        }
    }

    #[test]
    fn explicit_rules_beat_recipes_and_crystals_transmute() {
        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::starter_vanilla_recipes();

        // Torch has both a recipe and an explicit Aether Torch rule.
        for (input, output) in [(29, 5337), (109, 5339), (1291, 5338), (8, 5353)] {
            assert_eq!(
                resolve(input, 4, false, false, &table, &recipes),
                transmuted(output, 4)
            );
        }
    }

    #[test]
    fn ore_downgrade_chain_reaches_copper() {
        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::new();
        for pair in ORE_CHAIN.windows(2) {
            assert_eq!(
                resolve(pair[0], 3, false, false, &table, &recipes),
                transmuted(pair[1], 3)
            );
        }
        assert_eq!(
            resolve(12, 3, true, true, &table, &recipes),
            ShimmerOutcome::Unchanged
        );
    }

    #[test]
    fn recipe_decrafting_scales_with_craft_multiples() {
        let table = ShimmerTable::new();
        let recipes = RecipeRegistry::starter_vanilla_recipes();

        // Wooden Sword: 7 Wood -> 1 sword.
        assert_eq!(
            resolve(24, 1, false, false, &table, &recipes),
            ShimmerOutcome::Decrafted(vec![(item(9), 7)])
        );
        // Wooden Arrow: 1 Wood + 1 Stone Block -> 5 arrows.
        assert_eq!(
            resolve(40, 10, false, false, &table, &recipes),
            ShimmerOutcome::Decrafted(vec![(item(9), 2), (item(3), 2)])
        );
        // Fewer than one complete craft cannot decraft.
        assert_eq!(
            resolve(40, 4, false, false, &table, &recipes),
            ShimmerOutcome::Unchanged
        );

        let mut custom = RecipeRegistry::new();
        custom.register(Recipe::new(0, item(500), 2).with_ingredients(vec![
            Ingredient::new(item(23), 3),
            Ingredient::new(item(3), 1),
        ]));
        assert_eq!(
            resolve(500, 5, false, false, &table, &custom),
            ShimmerOutcome::Decrafted(vec![(item(23), 6), (item(3), 2)])
        );
    }

    #[test]
    fn unknown_items_and_empty_stacks_remain_unchanged() {
        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::new();
        for count in [1, 0] {
            assert_eq!(
                resolve(500, count, true, true, &table, &recipes),
                ShimmerOutcome::Unchanged
            );
        }
    }

    #[test]
    fn coins_add_luck_scaled_by_value_and_count() {
        let copper = coin_luck(71, 1);
        let silver = coin_luck(72, 2);
        let gold = coin_luck(73, 3);
        let platinum = coin_luck(74, 4);
        assert_eq!(copper, COIN_LUCK_COPPER);
        assert_eq!(silver, COIN_LUCK_SILVER * 2.0);
        assert_eq!(gold, COIN_LUCK_GOLD * 3.0);
        assert_eq!(platinum, COIN_LUCK_PLATINUM * 4.0);
        assert!(copper < silver && silver < gold && gold < platinum);

        let table = ShimmerTable::vanilla_defaults();
        let recipes = RecipeRegistry::new();
        assert_eq!(
            resolve(71, 0, false, false, &table, &recipes),
            ShimmerOutcome::Unchanged
        );
    }

    #[test]
    fn table_insert_replaces_existing_rule() {
        let mut table = ShimmerTable::new();
        assert!(table.is_empty());
        table.insert(ShimmerRule::new(item(100), item(200)));
        table.insert(ShimmerRule::new(item(100), item(300)));
        assert_eq!(table.len(), 1);
        assert_eq!(table.rules().len(), 1);
        assert_eq!(
            table.rule_for(item(100), false, false),
            Some(ShimmerRule::new(item(100), item(300)))
        );
    }

    #[test]
    fn phasing_entry_open_air_timeout_and_cancel() {
        let mut state = ShimmerPhasingState::idle();
        assert!(!state.phasing && state.ticks_remaining == 0);
        assert!(!state.tick(false));
        assert!(!state.enter(0));

        // Enter, ignore re-entry, and advance through solid tiles.
        assert!(state.enter(5));
        assert!(!state.enter(10));
        assert!(state.tick(false));
        assert_eq!(state.ticks_remaining, 4);

        // Reaching an open air pocket ends phasing immediately.
        assert!(!state.tick(true));
        assert!(!state.phasing && state.ticks_remaining == 0);

        // Short timer expires after the remaining ticks.
        assert!(state.enter(2));
        assert!(state.tick(false));
        assert!(!state.tick(false));
        assert!(!state.phasing && state.ticks_remaining == 0);

        // Default duration and explicit cancel.
        assert!(state.enter_default());
        assert_eq!(
            state.ticks_remaining,
            ShimmerPhasingState::DEFAULT_DURATION_TICKS
        );
        state.exit();
        assert!(!state.phasing && state.ticks_remaining == 0);

        // Constructor normalizes inconsistent states.
        assert_eq!(
            ShimmerPhasingState::new(true, 0),
            ShimmerPhasingState::idle()
        );
        assert_eq!(
            ShimmerPhasingState::new(false, 5),
            ShimmerPhasingState::idle()
        );
        assert_eq!(
            ShimmerPhasingState::new(true, 3),
            ShimmerPhasingState {
                phasing: true,
                ticks_remaining: 3
            }
        );
    }
}
