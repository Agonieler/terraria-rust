//! Recipe lookup and crafting transactions.
//!
//! Recipes are immutable data registered in a [`RecipeRegistry`]. Crafting
//! checks the environment, stations, liquids, biomes, and every ingredient
//! before consuming anything from an [`ItemSource`].

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};
use tr_core::{IVec2, ItemId, TileId};

use crate::tiles::{LiquidKind, WorldTiles};

/// Bit flags describing liquids required by a recipe or present nearby.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct LiquidRequirement(u8);

impl LiquidRequirement {
    /// No liquid requirement.
    pub const NONE: Self = Self(0);
    /// Water is required.
    pub const WATER: Self = Self(1 << 0);
    /// Lava is required.
    pub const LAVA: Self = Self(1 << 1);
    /// Honey is required.
    pub const HONEY: Self = Self(1 << 2);
    /// Shimmer is required.
    pub const SHIMMER: Self = Self(1 << 3);
    /// Every known liquid flag.
    pub const ALL: Self = Self(Self::WATER.0 | Self::LAVA.0 | Self::HONEY.0 | Self::SHIMMER.0);

    /// Build a flag set from raw low-nibble bits. Unknown bits are discarded.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Return the raw bit representation.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether no liquid flag is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every flag in `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether at least one flag in `other` is set in `self`.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Combine two flag sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Keep only flags present in both sets.
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Convert a cell liquid kind to its single flag.
    pub const fn from_kind(kind: LiquidKind) -> Self {
        match kind {
            LiquidKind::None => Self::NONE,
            LiquidKind::Water => Self::WATER,
            LiquidKind::Lava => Self::LAVA,
            LiquidKind::Honey => Self::HONEY,
            LiquidKind::Shimmer => Self::SHIMMER,
        }
    }
}

impl BitOr for LiquidRequirement {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for LiquidRequirement {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for LiquidRequirement {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        self.intersection(rhs)
    }
}

impl BitAndAssign for LiquidRequirement {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for LiquidRequirement {
    type Output = Self;

    fn not(self) -> Self {
        Self((!self.0) & Self::ALL.0)
    }
}

impl From<LiquidRequirement> for u8 {
    fn from(value: LiquidRequirement) -> Self {
        value.bits()
    }
}

/// One item stack consumed by a recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ingredient {
    /// Item identifier consumed by the recipe.
    pub item_id: ItemId,
    /// Number of items consumed.
    pub count: u16,
}

impl Ingredient {
    /// Construct an ingredient requirement.
    pub const fn new(item_id: ItemId, count: u16) -> Self {
        Self { item_id, count }
    }
}

/// A named group of interchangeable items, such as any wood type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeGroup {
    /// Stable identifier referenced by recipe bindings.
    pub group_id: u16,
    /// Human-readable group name.
    pub name: &'static str,
    /// Items accepted by the group, in deterministic consumption order.
    pub accepted_items: Vec<ItemId>,
}

impl RecipeGroup {
    /// Construct a recipe group.
    pub const fn new(group_id: u16, name: &'static str, accepted_items: Vec<ItemId>) -> Self {
        Self {
            group_id,
            name,
            accepted_items,
        }
    }

    /// Whether an item belongs to this group.
    pub fn matches(&self, item_id: ItemId) -> bool {
        self.accepted_items.contains(&item_id)
    }

    /// Total available count across unique accepted items.
    pub fn total_count(&self, source: &dyn ItemSource) -> u32 {
        let mut seen: Vec<ItemId> = Vec::new();
        let mut total = 0u32;
        for &item_id in &self.accepted_items {
            if seen.contains(&item_id) {
                continue;
            }
            seen.push(item_id);
            total = total.saturating_add(source.count_item(item_id));
        }
        total
    }
}

/// A crafting recipe with material, station, liquid, and biome requirements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// Stable recipe identifier unique within a registry.
    pub id: u32,
    /// Item produced by a successful craft.
    pub output_item: ItemId,
    /// Stack size produced by a successful craft.
    pub output_count: u16,
    /// Required item stacks before group bindings are applied.
    pub ingredients: Vec<Ingredient>,
    /// Crafting station tiles that must all be nearby.
    pub required_tiles: Vec<TileId>,
    /// Required liquid flags in [`LiquidRequirement`] bit form.
    pub liquids: u8,
    /// Whether the craft must occur in a snow biome.
    pub need_snow_biome: bool,
    /// Whether the craft must occur in a graveyard.
    pub need_graveyard: bool,
}

impl Recipe {
    /// Construct an empty-hand recipe with no requirements beyond output.
    pub fn new(id: u32, output_item: ItemId, output_count: u16) -> Self {
        Self {
            id,
            output_item,
            output_count,
            ingredients: Vec::new(),
            required_tiles: Vec::new(),
            liquids: LiquidRequirement::NONE.bits(),
            need_snow_biome: false,
            need_graveyard: false,
        }
    }

    /// Replace the ingredient list.
    #[must_use]
    pub fn with_ingredients(mut self, ingredients: Vec<Ingredient>) -> Self {
        self.ingredients = ingredients;
        self
    }

    /// Replace the required station tiles.
    #[must_use]
    pub fn with_required_tiles(mut self, required_tiles: Vec<TileId>) -> Self {
        self.required_tiles = required_tiles;
        self
    }

    /// Replace the liquid requirement bits.
    #[must_use]
    pub fn with_liquids(mut self, liquids: LiquidRequirement) -> Self {
        self.liquids = liquids.bits();
        self
    }

    /// Require a snow biome.
    #[must_use]
    pub fn with_snow_biome(mut self) -> Self {
        self.need_snow_biome = true;
        self
    }

    /// Require a graveyard.
    #[must_use]
    pub fn with_graveyard(mut self) -> Self {
        self.need_graveyard = true;
        self
    }

    /// Whether the given environment satisfies all non-item requirements.
    pub fn environment_matches(&self, env: &CraftingEnvironment) -> bool {
        if (env.nearby_liquids & self.liquids) != self.liquids {
            return false;
        }
        if self.need_snow_biome && !env.in_snow_biome {
            return false;
        }
        if self.need_graveyard && !env.in_graveyard {
            return false;
        }
        self.required_tiles
            .iter()
            .all(|tile| env.nearby_tiles.contains(tile))
    }
}

/// Observable surroundings used to validate crafting requirements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftingEnvironment {
    /// Unique active tiles found around the crafting position.
    pub nearby_tiles: Vec<TileId>,
    /// Liquid flags in [`LiquidRequirement`] bit form.
    pub nearby_liquids: u8,
    /// Whether the crafting position lies in a snow biome.
    pub in_snow_biome: bool,
    /// Whether the crafting position lies in a graveyard.
    pub in_graveyard: bool,
}

impl CraftingEnvironment {
    /// Construct an empty environment with no stations, liquids, or biomes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a station tile is nearby.
    pub fn has_tile(&self, tile: TileId) -> bool {
        self.nearby_tiles.contains(&tile)
    }

    /// Whether all liquids in `requirement` are nearby.
    pub fn has_liquid(&self, requirement: LiquidRequirement) -> bool {
        (self.nearby_liquids & requirement.bits()) == requirement.bits()
    }

    /// Scan a rectangular tile neighborhood around `center`.
    ///
    /// Tile IDs are deduplicated and sorted for deterministic output. Liquid
    /// bits reflect every liquid cell with a nonzero amount in the scan.
    /// Biome flags are left false because [`WorldTiles`] carries no biome data.
    pub fn scan_around(world: &WorldTiles, center: IVec2, radius_x: i32, radius_y: i32) -> Self {
        let mut env = Self::default();
        let width = i64::try_from(world.width()).unwrap_or(i64::MAX);
        let height = i64::try_from(world.height()).unwrap_or(i64::MAX);
        if width <= 0 || height <= 0 {
            return env;
        }

        let rx = i64::from(radius_x.max(0));
        let ry = i64::from(radius_y.max(0));
        let cx = i64::from(center.x);
        let cy = i64::from(center.y);
        let min_x = cx.saturating_sub(rx).max(0);
        let max_x = cx
            .saturating_add(rx)
            .min(width - 1)
            .min(i64::from(i32::MAX));
        let min_y = cy.saturating_sub(ry).max(0);
        let max_y = cy
            .saturating_add(ry)
            .min(height - 1)
            .min(i64::from(i32::MAX));
        if min_x > max_x || min_y > max_y {
            return env;
        }

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let position = IVec2::new(x as i32, y as i32);
                let Some(cell) = world.get(position) else {
                    continue;
                };
                if let Some(tile) = cell.active {
                    if !env.nearby_tiles.contains(&tile) {
                        env.nearby_tiles.push(tile);
                    }
                }
                if cell.liquid_kind.is_liquid() && cell.liquid_amount > 0 {
                    env.nearby_liquids |= LiquidRequirement::from_kind(cell.liquid_kind).bits();
                }
            }
        }
        env.nearby_tiles.sort_unstable();
        env
    }
}

/// Inventory view used by recipe matching and crafting transactions.
pub trait ItemSource {
    /// Number of items with `id` currently available.
    fn count_item(&self, id: ItemId) -> u32;

    /// Consume `count` items with `id`, returning whether it succeeded.
    ///
    /// Implementations must not partially consume when fewer than `count`
    /// items are available.
    fn consume_item(&mut self, id: ItemId, count: u32) -> bool;
}

/// Recipe group identifier for interchangeable wood items.
pub const RECIPE_GROUP_WOOD: u16 = 0;
/// Recipe group identifier for interchangeable iron-tier bars.
pub const RECIPE_GROUP_IRON_BAR: u16 = 1;
/// Recipe group identifier for interchangeable evil-tier bars.
pub const RECIPE_GROUP_EVIL_BAR: u16 = 2;

/// Data-driven recipe catalog with optional recipe-group bindings.
#[derive(Clone, Debug, Default)]
pub struct RecipeRegistry {
    recipes: Vec<Recipe>,
    groups: Vec<RecipeGroup>,
    group_bindings: Vec<Vec<(usize, u16)>>,
}

impl RecipeRegistry {
    /// Construct an empty recipe registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a recipe and return its index in the catalog.
    pub fn register(&mut self, recipe: Recipe) -> usize {
        let index = self.recipes.len();
        self.recipes.push(recipe);
        self.group_bindings.push(Vec::new());
        index
    }

    /// Register a recipe with `(ingredient_index, group_id)` bindings.
    ///
    /// Bound ingredients draw from any accepted item in the referenced group.
    /// Invalid bindings are retained but treated as unsatisfiable.
    pub fn register_with_groups(&mut self, recipe: Recipe, bindings: &[(usize, u16)]) -> usize {
        let index = self.register(recipe);
        self.group_bindings[index] = bindings.to_vec();
        index
    }

    /// Register or replace a recipe group, returning its catalog index.
    pub fn register_group(&mut self, group: RecipeGroup) -> usize {
        if let Some(index) = self
            .groups
            .iter()
            .position(|existing| existing.group_id == group.group_id)
        {
            self.groups[index] = group;
            index
        } else {
            let index = self.groups.len();
            self.groups.push(group);
            index
        }
    }

    /// All registered recipes in registration order.
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// Look up one registered recipe by index.
    pub fn recipe(&self, index: usize) -> Option<&Recipe> {
        self.recipes.get(index)
    }

    /// All registered recipe groups.
    pub fn groups(&self) -> &[RecipeGroup] {
        &self.groups
    }

    /// Look up a recipe group by its stable identifier.
    pub fn group(&self, group_id: u16) -> Option<&RecipeGroup> {
        self.groups.iter().find(|group| group.group_id == group_id)
    }

    /// Number of registered recipes.
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether no recipes are registered.
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// Indices of all recipes currently craftable with `source` in `env`.
    pub fn available_recipes(
        &self,
        source: &dyn ItemSource,
        env: &CraftingEnvironment,
    ) -> Vec<usize> {
        let mut available = Vec::new();
        for index in 0..self.recipes.len() {
            if self.can_craft(index, source, env) {
                available.push(index);
            }
        }
        available
    }

    /// Whether a recipe can be crafted without consuming any items.
    pub fn can_craft(
        &self,
        recipe_index: usize,
        source: &dyn ItemSource,
        env: &CraftingEnvironment,
    ) -> bool {
        let Some(recipe) = self.recipes.get(recipe_index) else {
            return false;
        };
        recipe.environment_matches(env) && self.plan_craft(recipe_index, source).is_some()
    }

    /// Craft a recipe, atomically consuming all ingredients on success.
    ///
    /// Returns the produced item and stack size. Missing recipes, unmet
    /// environment requirements, invalid group bindings, or insufficient
    /// ingredients return `None` without consuming anything.
    pub fn craft(
        &self,
        recipe_index: usize,
        source: &mut dyn ItemSource,
        env: &CraftingEnvironment,
    ) -> Option<(ItemId, u16)> {
        let recipe = self.recipes.get(recipe_index)?;
        if !recipe.environment_matches(env) {
            return None;
        }
        let plan = self.plan_craft(recipe_index, &*source)?;
        for (item_id, count) in plan {
            if count > 0 && !source.consume_item(item_id, count) {
                return None;
            }
        }
        Some((recipe.output_item, recipe.output_count))
    }

    /// Compute aggregate item consumption without mutating the source.
    fn plan_craft(
        &self,
        recipe_index: usize,
        source: &dyn ItemSource,
    ) -> Option<Vec<(ItemId, u32)>> {
        let recipe = self.recipes.get(recipe_index)?;
        let bindings = self.group_bindings.get(recipe_index)?;

        let mut group_for: Vec<Option<&RecipeGroup>> = vec![None; recipe.ingredients.len()];
        for &(ingredient_index, group_id) in bindings {
            let slot = group_for.get_mut(ingredient_index)?;
            if slot.is_some() {
                return None;
            }
            *slot = Some(self.group(group_id)?);
        }

        let mut fixed: BTreeMap<ItemId, u32> = BTreeMap::new();
        let mut groups: Vec<(&RecipeGroup, u32)> = Vec::new();
        for (ingredient, group) in recipe.ingredients.iter().zip(group_for) {
            let needed = u32::from(ingredient.count);
            if needed == 0 {
                continue;
            }
            if let Some(group) = group {
                groups.push((group, needed));
            } else {
                let entry = fixed.entry(ingredient.item_id).or_insert(0);
                *entry = entry.checked_add(needed)?;
            }
        }

        let mut remaining: BTreeMap<ItemId, u32> = BTreeMap::new();
        let mut plan: BTreeMap<ItemId, u32> = BTreeMap::new();

        for (item_id, needed) in fixed {
            let available = *remaining
                .entry(item_id)
                .or_insert_with(|| source.count_item(item_id));
            if available < needed {
                return None;
            }
            remaining.insert(item_id, available - needed);
            plan.insert(item_id, needed);
        }

        for (group, needed) in groups {
            let mut unique: Vec<ItemId> = Vec::new();
            let mut available_total = 0u32;
            for &item_id in &group.accepted_items {
                if unique.contains(&item_id) {
                    continue;
                }
                unique.push(item_id);
                let available = *remaining
                    .entry(item_id)
                    .or_insert_with(|| source.count_item(item_id));
                available_total = available_total.saturating_add(available);
            }
            if available_total < needed {
                return None;
            }

            let mut left = needed;
            for item_id in unique {
                if left == 0 {
                    break;
                }
                let available = remaining.get(&item_id).copied().unwrap_or(0);
                let take = available.min(left);
                if take > 0 {
                    remaining.insert(item_id, available - take);
                    let entry = plan.entry(item_id).or_insert(0);
                    *entry = entry.checked_add(take)?;
                    left -= take;
                }
            }
            if left != 0 {
                return None;
            }
        }

        Some(plan.into_iter().collect())
    }

    /// Registry seeded with core vanilla early-game recipes.
    pub fn starter_vanilla_recipes() -> Self {
        const TILE_WORK_BENCH: u16 = 18;

        const ITEM_TORCH: u16 = 8;
        const ITEM_WOOD: u16 = 9;
        const ITEM_STONE_BLOCK: u16 = 3;
        const ITEM_IRON_ANVIL: u16 = 15;
        const ITEM_FURNACE: u16 = 17;
        const ITEM_IRON_BAR: u16 = 22;
        const ITEM_GEL: u16 = 23;
        const ITEM_WOODEN_SWORD: u16 = 24;
        const ITEM_WORK_BENCH: u16 = 36;
        const ITEM_WOODEN_ARROW: u16 = 40;
        const ITEM_WOODEN_BOW: u16 = 43;
        const ITEM_CHEST: u16 = 58;
        const ITEM_WOODEN_PLATFORM: u16 = 94;
        const ITEM_LEAD_BAR: u16 = 704;
        const ITEM_CAMPFIRE: u16 = 966;
        const ITEM_DEMONITE_BAR: u16 = 57;
        const ITEM_CRIMTANE_BAR: u16 = 1257;
        const WOOD_VARIANTS: [u16; 9] = [9, 619, 620, 621, 911, 1729, 2260, 2504, 2518];

        fn item(raw: u16) -> ItemId {
            ItemId::new(raw).expect("starter recipe item ID must be valid")
        }

        fn tile(raw: u16) -> TileId {
            TileId::new(raw).expect("starter recipe tile ID must be valid")
        }

        let mut registry = Self::new();
        registry.register_group(RecipeGroup::new(
            RECIPE_GROUP_WOOD,
            "Wood",
            WOOD_VARIANTS.iter().map(|&raw| item(raw)).collect(),
        ));
        registry.register_group(RecipeGroup::new(
            RECIPE_GROUP_IRON_BAR,
            "IronBar",
            vec![item(ITEM_IRON_BAR), item(ITEM_LEAD_BAR)],
        ));
        registry.register_group(RecipeGroup::new(
            RECIPE_GROUP_EVIL_BAR,
            "EvilBar",
            vec![item(ITEM_DEMONITE_BAR), item(ITEM_CRIMTANE_BAR)],
        ));

        let wood = || Ingredient::new(item(ITEM_WOOD), 1);
        let work_bench_tile = || vec![tile(TILE_WORK_BENCH)];

        let work_bench = Recipe::new(0, item(ITEM_WORK_BENCH), 1)
            .with_ingredients(vec![Ingredient::new(item(ITEM_WOOD), 10)]);
        registry.register_with_groups(work_bench, &[(0, RECIPE_GROUP_WOOD)]);

        let torch = Recipe::new(1, item(ITEM_TORCH), 3)
            .with_ingredients(vec![wood(), Ingredient::new(item(ITEM_GEL), 1)]);
        registry.register_with_groups(torch, &[(0, RECIPE_GROUP_WOOD)]);

        let platform = Recipe::new(2, item(ITEM_WOODEN_PLATFORM), 2)
            .with_ingredients(vec![wood()])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(platform, &[(0, RECIPE_GROUP_WOOD)]);

        let furnace = Recipe::new(3, item(ITEM_FURNACE), 1)
            .with_ingredients(vec![
                Ingredient::new(item(ITEM_STONE_BLOCK), 20),
                Ingredient::new(item(ITEM_WOOD), 4),
                Ingredient::new(item(ITEM_TORCH), 3),
            ])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(furnace, &[(1, RECIPE_GROUP_WOOD)]);

        let iron_anvil = Recipe::new(4, item(ITEM_IRON_ANVIL), 1)
            .with_ingredients(vec![Ingredient::new(item(ITEM_IRON_BAR), 5)])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(iron_anvil, &[(0, RECIPE_GROUP_IRON_BAR)]);

        let campfire = Recipe::new(5, item(ITEM_CAMPFIRE), 1).with_ingredients(vec![
            Ingredient::new(item(ITEM_WOOD), 10),
            Ingredient::new(item(ITEM_TORCH), 5),
        ]);
        registry.register_with_groups(campfire, &[(0, RECIPE_GROUP_WOOD)]);

        let wooden_sword = Recipe::new(6, item(ITEM_WOODEN_SWORD), 1)
            .with_ingredients(vec![Ingredient::new(item(ITEM_WOOD), 7)])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(wooden_sword, &[(0, RECIPE_GROUP_WOOD)]);

        let wooden_bow = Recipe::new(7, item(ITEM_WOODEN_BOW), 1)
            .with_ingredients(vec![Ingredient::new(item(ITEM_WOOD), 10)])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(wooden_bow, &[(0, RECIPE_GROUP_WOOD)]);

        let wooden_arrow = Recipe::new(8, item(ITEM_WOODEN_ARROW), 5)
            .with_ingredients(vec![wood(), Ingredient::new(item(ITEM_STONE_BLOCK), 1)])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(wooden_arrow, &[(0, RECIPE_GROUP_WOOD)]);

        let chest = Recipe::new(9, item(ITEM_CHEST), 1)
            .with_ingredients(vec![
                Ingredient::new(item(ITEM_WOOD), 8),
                Ingredient::new(item(ITEM_IRON_BAR), 2),
            ])
            .with_required_tiles(work_bench_tile());
        registry.register_with_groups(chest, &[(0, RECIPE_GROUP_WOOD), (1, RECIPE_GROUP_IRON_BAR)]);

        registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default)]
    struct TestInventory {
        items: BTreeMap<ItemId, u32>,
    }

    impl TestInventory {
        fn with(mut self, id: ItemId, count: u32) -> Self {
            self.add(id, count);
            self
        }

        fn add(&mut self, id: ItemId, count: u32) {
            let entry = self.items.entry(id).or_insert(0);
            *entry = entry.saturating_add(count);
        }

        fn count(&self, id: ItemId) -> u32 {
            self.items.get(&id).copied().unwrap_or(0)
        }
    }

    impl ItemSource for TestInventory {
        fn count_item(&self, id: ItemId) -> u32 {
            self.items.get(&id).copied().unwrap_or(0)
        }

        fn consume_item(&mut self, id: ItemId, count: u32) -> bool {
            let available = self.count_item(id);
            if available < count {
                return false;
            }
            let left = available - count;
            if left == 0 {
                self.items.remove(&id);
            } else {
                self.items.insert(id, left);
            }
            true
        }
    }

    fn item(raw: u16) -> ItemId {
        ItemId::new(raw).unwrap()
    }

    fn tile(raw: u16) -> TileId {
        TileId::new(raw).unwrap()
    }

    fn ingredients(pairs: &[(u16, u16)]) -> Vec<Ingredient> {
        pairs
            .iter()
            .map(|&(raw, count)| Ingredient::new(item(raw), count))
            .collect()
    }

    #[test]
    fn liquid_flags_and_recipe_groups_are_composable() {
        let water_lava = LiquidRequirement::WATER | LiquidRequirement::LAVA;
        assert_eq!(water_lava.bits(), 0b0011);
        assert!(water_lava.contains(LiquidRequirement::WATER));
        assert!(water_lava.intersects(LiquidRequirement::LAVA));
        assert!(!water_lava.contains(LiquidRequirement::HONEY));
        assert_eq!(
            water_lava & LiquidRequirement::WATER,
            LiquidRequirement::WATER
        );
        assert_eq!(
            LiquidRequirement::ALL & !LiquidRequirement::SHIMMER,
            LiquidRequirement::WATER | LiquidRequirement::LAVA | LiquidRequirement::HONEY
        );
        assert_eq!(LiquidRequirement::from_bits(0xFF), LiquidRequirement::ALL);
        assert!(LiquidRequirement::NONE.is_empty());
        assert_eq!(
            LiquidRequirement::from_kind(LiquidKind::Shimmer),
            LiquidRequirement::SHIMMER
        );

        let group = RecipeGroup::new(7, "Test", vec![item(1), item(2), item(1)]);
        assert!(group.matches(item(2)));
        assert!(!group.matches(item(3)));
        let inventory = TestInventory::default().with(item(1), 4).with(item(2), 3);
        assert_eq!(group.total_count(&inventory), 7);
        assert_eq!(Ingredient::new(item(9), 5).count, 5);
    }

    #[test]
    fn scan_around_collects_unique_tiles_and_liquid_flags() {
        let mut world = WorldTiles::new(12, 10);
        world.set_tile(IVec2::new(5, 5), tile(18));
        world.set_tile(IVec2::new(6, 6), tile(18));
        world.set_tile(IVec2::new(4, 5), tile(17));
        world.set_tile(IVec2::new(10, 9), tile(16));
        world.set_liquid(IVec2::new(5, 5), LiquidKind::Water, 128);
        world.set_liquid(IVec2::new(3, 4), LiquidKind::Lava, 64);
        world.set_liquid(IVec2::new(8, 5), LiquidKind::Honey, 32);
        world.set_liquid(IVec2::new(5, 6), LiquidKind::Shimmer, 0);

        let env = CraftingEnvironment::scan_around(&world, IVec2::new(5, 5), 2, 2);
        assert_eq!(env.nearby_tiles, vec![tile(17), tile(18)]);
        assert_eq!(
            env.nearby_liquids,
            (LiquidRequirement::WATER | LiquidRequirement::LAVA).bits()
        );
        assert!(env.has_tile(tile(18)));
        assert!(!env.has_tile(tile(16)));
        assert!(env.has_liquid(LiquidRequirement::WATER));
        assert!(env.has_liquid(LiquidRequirement::LAVA));
        assert!(!env.has_liquid(LiquidRequirement::HONEY));
        assert!(!env.has_liquid(LiquidRequirement::SHIMMER));
        assert!(!env.in_snow_biome);
        assert!(!env.in_graveyard);
    }

    #[test]
    fn scan_around_handles_bounds_radii_and_empty_worlds() {
        let empty = WorldTiles::new(0, 0);
        assert_eq!(
            CraftingEnvironment::scan_around(&empty, IVec2::new(0, 0), 4, 4),
            CraftingEnvironment::default()
        );

        let mut world = WorldTiles::new(5, 5);
        world.set_tile(IVec2::new(0, 0), tile(1));
        world.set_tile(IVec2::new(2, 2), tile(2));
        world.set_tile(IVec2::new(4, 4), tile(3));

        let from_outside = CraftingEnvironment::scan_around(&world, IVec2::new(-2, -2), 2, 2);
        assert!(from_outside.has_tile(tile(1)));
        assert!(!from_outside.has_tile(tile(2)));

        let zero_radius = CraftingEnvironment::scan_around(&world, IVec2::new(2, 2), 0, 0);
        assert_eq!(zero_radius.nearby_tiles, vec![tile(2)]);

        let negative_radius = CraftingEnvironment::scan_around(&world, IVec2::new(2, 2), -5, -3);
        assert_eq!(negative_radius.nearby_tiles, vec![tile(2)]);

        let huge_radius =
            CraftingEnvironment::scan_around(&world, IVec2::new(2, 2), i32::MAX, i32::MAX);
        assert_eq!(huge_radius.nearby_tiles, vec![tile(1), tile(2), tile(3)]);

        let far_away = CraftingEnvironment::scan_around(&world, IVec2::new(100, 100), 1, 1);
        assert!(far_away.nearby_tiles.is_empty());
    }

    #[test]
    fn scan_around_detects_every_liquid_kind() {
        let mut world = WorldTiles::new(5, 5);
        world.set_liquid(IVec2::new(1, 1), LiquidKind::Water, 1);
        world.set_liquid(IVec2::new(2, 1), LiquidKind::Lava, 2);
        world.set_liquid(IVec2::new(3, 1), LiquidKind::Honey, 3);
        world.set_liquid(IVec2::new(2, 2), LiquidKind::Shimmer, 4);

        let env = CraftingEnvironment::scan_around(&world, IVec2::new(2, 2), 2, 2);
        assert_eq!(env.nearby_liquids, LiquidRequirement::ALL.bits());
        assert!(env.has_liquid(LiquidRequirement::ALL));
    }

    #[test]
    fn crafting_is_atomic_and_aggregates_duplicate_ingredients() {
        let mut registry = RecipeRegistry::new();
        let index = registry.register(
            Recipe::new(0, item(100), 3).with_ingredients(ingredients(&[(1, 2), (2, 1)])),
        );
        assert_eq!(index, 0);

        let mut inventory = TestInventory::default().with(item(1), 5).with(item(2), 1);
        let env = CraftingEnvironment::new();
        assert!(registry.can_craft(0, &inventory, &env));
        assert_eq!(
            registry.craft(0, &mut inventory, &env),
            Some((item(100), 3))
        );
        assert_eq!(inventory.count(item(1)), 3);
        assert_eq!(inventory.count(item(2)), 0);

        assert!(!registry.can_craft(0, &inventory, &env));
        assert_eq!(registry.craft(0, &mut inventory, &env), None);
        assert_eq!(inventory.count(item(1)), 3);
        assert_eq!(inventory.count(item(2)), 0);

        let duplicate =
            Recipe::new(1, item(101), 1).with_ingredients(ingredients(&[(1, 3), (1, 4)]));
        let duplicate_index = registry.register(duplicate);

        let mut short = TestInventory::default().with(item(1), 6);
        assert!(!registry.can_craft(duplicate_index, &short, &env));
        assert_eq!(registry.craft(duplicate_index, &mut short, &env), None);
        assert_eq!(short.count(item(1)), 6);

        let mut exact = TestInventory::default().with(item(1), 7);
        assert!(registry.can_craft(duplicate_index, &exact, &env));
        assert_eq!(
            registry.craft(duplicate_index, &mut exact, &env),
            Some((item(101), 1))
        );
        assert_eq!(exact.count(item(1)), 0);

        assert!(!registry.can_craft(99, &exact, &env));
        assert_eq!(registry.craft(99, &mut exact, &env), None);
    }

    #[test]
    fn availability_checks_stations_liquids_and_biomes() {
        let mut registry = RecipeRegistry::new();
        registry.register(Recipe::new(0, item(50), 1));
        registry.register(
            Recipe::new(1, item(51), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_required_tiles(vec![tile(18)]),
        );
        registry.register(
            Recipe::new(2, item(52), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_liquids(LiquidRequirement::WATER),
        );
        registry.register(
            Recipe::new(3, item(53), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_snow_biome(),
        );
        registry.register(
            Recipe::new(4, item(54), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_graveyard(),
        );
        registry.register(
            Recipe::new(5, item(55), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_required_tiles(vec![tile(18), tile(17)]),
        );
        registry.register(
            Recipe::new(6, item(56), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_liquids(LiquidRequirement::WATER | LiquidRequirement::HONEY),
        );

        let inventory = TestInventory::default().with(item(1), 20);
        let mut env = CraftingEnvironment::new();
        assert_eq!(registry.available_recipes(&inventory, &env), vec![0]);

        env.nearby_tiles.push(tile(18));
        assert_eq!(registry.available_recipes(&inventory, &env), vec![0, 1]);

        env.nearby_liquids = LiquidRequirement::WATER.bits();
        assert_eq!(registry.available_recipes(&inventory, &env), vec![0, 1, 2]);
        assert!(!registry.can_craft(6, &inventory, &env));

        env.nearby_liquids |= LiquidRequirement::HONEY.bits();
        assert!(registry.can_craft(6, &inventory, &env));
        assert_eq!(
            registry.available_recipes(&inventory, &env),
            vec![0, 1, 2, 6]
        );

        env.in_snow_biome = true;
        env.in_graveyard = true;
        assert_eq!(
            registry.available_recipes(&inventory, &env),
            vec![0, 1, 2, 3, 4, 6]
        );

        env.nearby_tiles.push(tile(17));
        assert_eq!(
            registry.available_recipes(&inventory, &env),
            vec![0, 1, 2, 3, 4, 5, 6]
        );

        let empty = TestInventory::default();
        assert_eq!(registry.available_recipes(&empty, &env), vec![0]);
    }

    #[test]
    fn liquid_proximity_from_scan_enables_crafting() {
        let mut world = WorldTiles::new(8, 8);
        world.set_liquid(IVec2::new(3, 3), LiquidKind::Water, 255);
        let dry_env = CraftingEnvironment::scan_around(&world, IVec2::new(0, 0), 1, 1);
        let wet_env = CraftingEnvironment::scan_around(&world, IVec2::new(3, 3), 1, 1);

        let mut registry = RecipeRegistry::new();
        registry.register(
            Recipe::new(0, item(70), 1)
                .with_ingredients(ingredients(&[(1, 1)]))
                .with_liquids(LiquidRequirement::WATER),
        );
        let mut inventory = TestInventory::default().with(item(1), 2);
        assert_eq!(registry.craft(0, &mut inventory, &dry_env), None);
        assert_eq!(inventory.count(item(1)), 2);
        assert_eq!(
            registry.craft(0, &mut inventory, &wet_env),
            Some((item(70), 1))
        );
        assert_eq!(inventory.count(item(1)), 1);
    }

    #[test]
    fn recipe_group_bindings_pool_accepted_items_atomically() {
        let mut registry = RecipeRegistry::new();
        registry.register_group(RecipeGroup::new(
            7,
            "Wood",
            vec![item(9), item(619), item(9)],
        ));
        let mut inventory = TestInventory::default().with(item(9), 4).with(item(619), 3);
        let env = CraftingEnvironment::new();

        let fixed_and_group =
            Recipe::new(0, item(94), 2).with_ingredients(ingredients(&[(9, 2), (9, 5)]));
        let index = registry.register_with_groups(fixed_and_group, &[(1, 7)]);
        assert!(registry.can_craft(index, &inventory, &env));
        assert_eq!(
            registry.craft(index, &mut inventory, &env),
            Some((item(94), 2))
        );
        assert_eq!(inventory.count(item(9)), 0);
        assert_eq!(inventory.count(item(619)), 0);
        assert_eq!(inventory.count(item(9)), 0);

        let mut short = TestInventory::default().with(item(9), 1).with(item(619), 3);
        let need_five = Recipe::new(1, item(95), 1).with_ingredients(ingredients(&[(9, 5)]));
        let need_five_index = registry.register_with_groups(need_five, &[(0, 7)]);
        assert!(!registry.can_craft(need_five_index, &short, &env));
        assert_eq!(registry.craft(need_five_index, &mut short, &env), None);
        assert_eq!(short.count(item(9)), 1);
        assert_eq!(short.count(item(619)), 3);

        short.add(item(619), 1);
        assert_eq!(
            registry.craft(need_five_index, &mut short, &env),
            Some((item(95), 1))
        );
        assert_eq!(short.count(item(9)), 0);
        assert_eq!(short.count(item(619)), 0);

        let invalid = Recipe::new(2, item(96), 1).with_ingredients(ingredients(&[(9, 1)]));
        let invalid_index = registry.register_with_groups(invalid, &[(0, 99)]);
        let mut good = TestInventory::default().with(item(9), 1);
        assert!(!registry.can_craft(invalid_index, &good, &env));
        assert_eq!(registry.craft(invalid_index, &mut good, &env), None);
        assert_eq!(good.count(item(9)), 1);

        let out_of_range = Recipe::new(3, item(97), 1).with_ingredients(ingredients(&[(9, 1)]));
        let out_of_range_index = registry.register_with_groups(out_of_range, &[(4, 7)]);
        assert!(!registry.can_craft(out_of_range_index, &good, &env));
        assert_eq!(good.count(item(9)), 1);
    }

    #[test]
    fn environment_requirements_require_all_tiles_and_block_unmet_crafts() {
        let mut registry = RecipeRegistry::new();
        let index = registry.register(
            Recipe::new(0, item(80), 1)
                .with_ingredients(ingredients(&[(1, 2)]))
                .with_required_tiles(vec![tile(18), tile(17)])
                .with_liquids(LiquidRequirement::HONEY)
                .with_snow_biome(),
        );
        let mut inventory = TestInventory::default().with(item(1), 2);

        let mut env = CraftingEnvironment::new();
        assert_eq!(registry.craft(index, &mut inventory, &env), None);
        assert_eq!(inventory.count(item(1)), 2);

        env.nearby_tiles.push(tile(18));
        env.nearby_tiles.push(tile(17));
        env.nearby_liquids = LiquidRequirement::HONEY.bits();
        assert_eq!(registry.craft(index, &mut inventory, &env), None);
        assert_eq!(inventory.count(item(1)), 2);

        env.in_snow_biome = true;
        assert!(registry.can_craft(index, &inventory, &env));
        assert_eq!(
            registry.craft(index, &mut inventory, &env),
            Some((item(80), 1))
        );
        assert_eq!(inventory.count(item(1)), 0);
    }

    #[test]
    fn starter_vanilla_recipes_have_expected_contents() {
        let registry = RecipeRegistry::starter_vanilla_recipes();
        assert_eq!(registry.len(), 10);
        assert!(!registry.is_empty());
        assert_eq!(registry.groups().len(), 3);

        let expected_outputs = [
            (36u16, 1u16),
            (8, 3),
            (94, 2),
            (17, 1),
            (15, 1),
            (966, 1),
            (24, 1),
            (43, 1),
            (40, 5),
            (58, 1),
        ];
        for (index, (raw_item, raw_count)) in expected_outputs.iter().enumerate() {
            let recipe = registry.recipe(index).unwrap();
            assert_eq!(recipe.id, index as u32);
            assert_eq!(recipe.output_item, item(*raw_item));
            assert_eq!(recipe.output_count, *raw_count);
        }

        let wood_group = registry.group(RECIPE_GROUP_WOOD).unwrap();
        assert_eq!(wood_group.name, "Wood");
        assert!(wood_group.matches(item(9)));
        assert!(wood_group.matches(item(2504)));

        let iron_group = registry.group(RECIPE_GROUP_IRON_BAR).unwrap();
        assert_eq!(iron_group.name, "IronBar");
        assert!(iron_group.matches(item(22)));
        assert!(iron_group.matches(item(704)));

        let evil_group = registry.group(RECIPE_GROUP_EVIL_BAR).unwrap();
        assert_eq!(evil_group.name, "EvilBar");
        assert!(evil_group.matches(item(57)));
        assert!(evil_group.matches(item(1257)));

        let work_bench = registry.recipe(0).unwrap();
        assert!(work_bench.ingredients.eq(&ingredients(&[(9, 10)])));
        assert!(work_bench.required_tiles.is_empty());

        let furnace = registry.recipe(3).unwrap();
        assert_eq!(furnace.required_tiles, vec![tile(18)]);
        assert!(
            furnace
                .ingredients
                .eq(&ingredients(&[(3, 20), (9, 4), (8, 3)]))
        );

        let anvil = registry.recipe(4).unwrap();
        assert_eq!(anvil.required_tiles, vec![tile(18)]);
        assert!(anvil.ingredients.eq(&ingredients(&[(22, 5)])));

        let arrow = registry.recipe(8).unwrap();
        assert_eq!(arrow.output_count, 5);
        assert_eq!(arrow.required_tiles, vec![tile(18)]);
    }

    #[test]
    fn starter_recipes_craft_early_game_progression() {
        let registry = RecipeRegistry::starter_vanilla_recipes();
        let mut inventory = TestInventory::default()
            .with(item(9), 60)
            .with(item(23), 5)
            .with(item(3), 25)
            .with(item(22), 10);
        let hand_env = CraftingEnvironment::new();

        assert!(registry.can_craft(0, &inventory, &hand_env));
        assert!(registry.can_craft(1, &inventory, &hand_env));
        assert!(!registry.can_craft(2, &inventory, &hand_env));

        for _ in 0..3 {
            let (output, count) = registry.craft(1, &mut inventory, &hand_env).unwrap();
            assert_eq!((output, count), (item(8), 3));
            inventory.add(output, u32::from(count));
        }
        assert_eq!(inventory.count(item(8)), 9);
        assert_eq!(inventory.count(item(9)), 57);
        assert_eq!(inventory.count(item(23)), 2);

        let campfire = registry.craft(5, &mut inventory, &hand_env).unwrap();
        assert_eq!(campfire, (item(966), 1));
        inventory.add(campfire.0, u32::from(campfire.1));
        let work_bench = registry.craft(0, &mut inventory, &hand_env).unwrap();
        assert_eq!(work_bench, (item(36), 1));
        inventory.add(work_bench.0, u32::from(work_bench.1));
        assert_eq!(inventory.count(item(9)), 37);
        assert_eq!(inventory.count(item(8)), 4);

        let mut world = WorldTiles::new(5, 5);
        world.set_tile(IVec2::new(2, 2), tile(18));
        let station_env = CraftingEnvironment::scan_around(&world, IVec2::new(2, 2), 1, 1);
        assert_eq!(
            registry.craft(3, &mut inventory, &station_env),
            Some((item(17), 1))
        );
        assert_eq!(
            registry.craft(4, &mut inventory, &station_env),
            Some((item(15), 1))
        );
        assert_eq!(
            registry.craft(6, &mut inventory, &station_env),
            Some((item(24), 1))
        );
        assert_eq!(
            registry.craft(7, &mut inventory, &station_env),
            Some((item(43), 1))
        );
        assert_eq!(
            registry.craft(8, &mut inventory, &station_env),
            Some((item(40), 5))
        );
        assert_eq!(
            registry.craft(2, &mut inventory, &station_env),
            Some((item(94), 2))
        );
        assert_eq!(
            registry.craft(9, &mut inventory, &station_env),
            Some((item(58), 1))
        );

        assert_eq!(inventory.count(item(3)), 4);
        assert_eq!(inventory.count(item(22)), 3);
        assert_eq!(inventory.count(item(9)), 6);
        assert_eq!(inventory.count(item(8)), 1);
    }

    #[test]
    fn starter_recipes_accept_alternate_wood_and_iron() {
        let registry = RecipeRegistry::starter_vanilla_recipes();
        let env = CraftingEnvironment::new();
        let mut inventory = TestInventory::default()
            .with(item(2504), 10)
            .with(item(704), 5);

        assert_eq!(registry.craft(0, &mut inventory, &env), Some((item(36), 1)));
        assert_eq!(inventory.count(item(2504)), 0);
        assert_eq!(inventory.count(item(9)), 0);

        let mut world = WorldTiles::new(3, 3);
        world.set_tile(IVec2::new(1, 1), tile(18));
        let station_env = CraftingEnvironment::scan_around(&world, IVec2::new(1, 1), 0, 0);
        assert_eq!(
            registry.craft(4, &mut inventory, &station_env),
            Some((item(15), 1))
        );
        assert_eq!(inventory.count(item(704)), 0);
    }
}
