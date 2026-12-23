//! Inventory, crafting, and chest interactions.
//!
//! [`InventoryUiState`] owns presentation-only state: whether the inventory
//! is open, the active tab, the stack held on the cursor, and recipe browsing
//! state. Slot interactions update local presentation state optimistically and
//! return a [`UiCommand`](crate::UiCommand) for the application to route to the
//! simulation.

use tr_core::ItemId;

use crate::UiCommand;

/// Default number of inventory slots in the player inventory grid.
pub const DEFAULT_INVENTORY_SLOTS: usize = 50;
/// Maximum stack size assumed for local merge previews.
pub const DEFAULT_MAX_STACK: u32 = 9999;
/// Number of crafting recipes visible in the scrollable list at once.
pub const CRAFTING_VISIBLE_RECIPES: usize = 10;

/// A concrete item stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemStack {
    /// Item identifier.
    pub item: ItemId,
    /// Positive stack count.
    pub stack: u32,
}

impl ItemStack {
    /// Construct a stack without clamping.
    pub const fn new(item: ItemId, stack: u32) -> Self {
        Self { item, stack }
    }

    /// Normalize an empty or oversized stack.
    pub fn normalized(self) -> Option<Self> {
        if self.stack == 0 {
            None
        } else {
            Some(Self {
                item: self.item,
                stack: self.stack.min(DEFAULT_MAX_STACK),
            })
        }
    }
}

/// One inventory slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InventorySlot {
    /// Stack contained in the slot, if any.
    pub stack: Option<ItemStack>,
    /// Whether the item is marked as a favorite.
    pub favorite: bool,
}

/// Top-level inventory panel tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InventoryTab {
    #[default]
    Inventory,
    Equipment,
    Crafting,
    Chest,
    Shop,
}

/// Presentation state for the inventory, crafting, chest, and shop panels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryUiState {
    /// Whether the inventory panel is visible.
    pub open: bool,
    /// Active tab.
    pub tab: InventoryTab,
    /// Stack currently held by the cursor.
    pub cursor: Option<ItemStack>,
    /// Inventory slots.
    pub slots: Vec<InventorySlot>,
    /// First visible recipe index.
    pub recipe_scroll: usize,
    /// Number of recipes available in the current crafting context.
    pub recipe_count: usize,
    /// Current recipe search filter, trimmed.
    pub recipe_filter: String,
}

impl Default for InventoryUiState {
    fn default() -> Self {
        Self::with_slot_count(DEFAULT_INVENTORY_SLOTS)
    }
}

impl InventoryUiState {
    /// Create closed inventory state with the default slot count.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create closed inventory state with a custom number of slots.
    pub fn with_slot_count(slot_count: usize) -> Self {
        Self {
            open: false,
            tab: InventoryTab::Inventory,
            cursor: None,
            slots: vec![InventorySlot::default(); slot_count],
            recipe_scroll: 0,
            recipe_count: 0,
            recipe_filter: String::new(),
        }
    }

    /// Open the inventory panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Close the inventory panel.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Toggle the inventory panel and return the corresponding command.
    pub fn toggle_open(&mut self) -> UiCommand {
        self.open = !self.open;
        UiCommand::ToggleInventory
    }

    /// Switch the active tab and return the corresponding command.
    pub fn set_tab(&mut self, tab: InventoryTab) -> UiCommand {
        self.tab = tab;
        UiCommand::SetInventoryTab(tab)
    }

    /// Number of inventory slots.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Borrow a slot.
    pub fn slot(&self, index: usize) -> Option<&InventorySlot> {
        self.slots.get(index)
    }

    /// Mutably borrow a slot.
    pub fn slot_mut(&mut self, index: usize) -> Option<&mut InventorySlot> {
        self.slots.get_mut(index)
    }

    /// Set a slot's stack, normalizing zero stacks to empty and clearing the
    /// favorite flag when a slot becomes empty.
    pub fn set_slot_stack(&mut self, index: usize, stack: Option<ItemStack>) -> bool {
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        match stack.and_then(ItemStack::normalized) {
            Some(stack) => {
                slot.stack = Some(stack);
                true
            }
            None => {
                slot.stack = None;
                slot.favorite = false;
                true
            }
        }
    }

    /// Set the cursor-held stack, normalizing zero stacks to empty.
    pub fn set_cursor(&mut self, stack: Option<ItemStack>) {
        self.cursor = stack.and_then(ItemStack::normalized);
    }

    /// Take the cursor-held stack, leaving the cursor empty.
    pub fn take_cursor(&mut self) -> Option<ItemStack> {
        self.cursor.take()
    }

    /// Primary click on a slot: pick up, place, merge same items, or swap.
    /// Returns `None` when the inventory is closed or the slot is invalid.
    pub fn click_slot(&mut self, index: usize) -> Option<UiCommand> {
        if !self.open || index >= self.slots.len() {
            return None;
        }
        let incoming = self.cursor.take();
        let slot = &mut self.slots[index];
        let existing = slot.stack.take();
        match (incoming, existing) {
            (None, Some(stack)) => {
                self.cursor = Some(stack);
            }
            (Some(stack), None) => {
                slot.stack = Some(stack);
            }
            (Some(cursor_stack), Some(slot_stack)) if cursor_stack.item == slot_stack.item => {
                let room = DEFAULT_MAX_STACK.saturating_sub(slot_stack.stack);
                let moved = cursor_stack.stack.min(room);
                slot.stack = Some(ItemStack {
                    item: slot_stack.item,
                    stack: slot_stack.stack + moved,
                });
                let remaining = cursor_stack.stack - moved;
                if remaining > 0 {
                    self.cursor = Some(ItemStack {
                        item: cursor_stack.item,
                        stack: remaining,
                    });
                }
            }
            (Some(cursor_stack), Some(slot_stack)) => {
                slot.stack = Some(cursor_stack);
                self.cursor = Some(slot_stack);
            }
            (None, None) => {}
        }
        if slot.stack.is_none() {
            slot.favorite = false;
        }
        Some(UiCommand::SlotClick { slot: index })
    }

    /// Split roughly half of a slot stack onto an empty cursor.
    /// Returns `None` when the inventory is closed or the slot is invalid.
    pub fn split_slot(&mut self, index: usize) -> Option<UiCommand> {
        if !self.open || index >= self.slots.len() {
            return None;
        }
        if self.cursor.is_none() {
            if let Some(stack) = self.slots[index].stack {
                if stack.stack >= 2 {
                    let taken = stack.stack.div_ceil(2);
                    let remaining = stack.stack - taken;
                    self.slots[index].stack = Some(ItemStack {
                        item: stack.item,
                        stack: remaining,
                    });
                    self.cursor = Some(ItemStack {
                        item: stack.item,
                        stack: taken,
                    });
                }
            }
        }
        Some(UiCommand::SlotSplit { slot: index })
    }

    /// Quick-move the stack out of a slot (for example inventory to chest).
    /// The local slot is cleared and an intent is returned for the simulation.
    pub fn quick_move_slot(&mut self, index: usize) -> Option<UiCommand> {
        if !self.open || index >= self.slots.len() {
            return None;
        }
        let slot = &mut self.slots[index];
        slot.stack = None;
        slot.favorite = false;
        Some(UiCommand::SlotQuickMove { slot: index })
    }

    /// Toggle the favorite flag of an occupied slot. Returns `None` when the
    /// inventory is closed, the slot is invalid, or the slot is empty.
    pub fn favorite_slot(&mut self, index: usize) -> Option<UiCommand> {
        if !self.open {
            return None;
        }
        let slot = self.slots.get_mut(index)?;
        slot.stack?;
        slot.favorite = !slot.favorite;
        Some(UiCommand::SlotFavorite { slot: index })
    }

    /// Trash the stack in a slot. Favorite slots are protected and return
    /// `None`. Returns `None` when the inventory is closed or the slot is invalid.
    pub fn trash_slot(&mut self, index: usize) -> Option<UiCommand> {
        if !self.open {
            return None;
        }
        let slot = self.slots.get_mut(index)?;
        if slot.favorite {
            return None;
        }
        slot.stack = None;
        Some(UiCommand::SlotTrash { slot: index })
    }

    /// Update the number of available recipes and clamp the scroll offset.
    pub fn set_recipe_count(&mut self, count: usize) {
        self.recipe_count = count;
        self.recipe_scroll = self.recipe_scroll.min(self.max_recipe_scroll());
    }

    /// Largest valid recipe scroll offset that still shows visible recipes.
    pub fn max_recipe_scroll(&self) -> usize {
        self.recipe_count.saturating_sub(CRAFTING_VISIBLE_RECIPES)
    }

    /// Scroll the recipe list by a signed delta, clamping at both ends.
    pub fn scroll_recipes(&mut self, delta: i32) -> UiCommand {
        let max = self.max_recipe_scroll() as i64;
        let next = (self.recipe_scroll as i64 + i64::from(delta)).clamp(0, max);
        self.recipe_scroll = next as usize;
        UiCommand::ScrollRecipes {
            offset: self.recipe_scroll,
        }
    }

    /// Set the recipe scroll offset directly, clamping to the valid range.
    pub fn set_recipe_scroll(&mut self, offset: usize) -> UiCommand {
        self.recipe_scroll = offset.min(self.max_recipe_scroll());
        UiCommand::ScrollRecipes {
            offset: self.recipe_scroll,
        }
    }

    /// Set the recipe search filter, trimming whitespace and resetting scroll.
    pub fn set_recipe_filter(&mut self, query: &str) -> UiCommand {
        self.recipe_filter = query.trim().to_string();
        self.recipe_scroll = 0;
        UiCommand::SetRecipeFilter {
            query: self.recipe_filter.clone(),
        }
    }

    /// Case-insensitive substring match against the current recipe filter.
    pub fn recipe_matches(&self, recipe_name: &str) -> bool {
        if self.recipe_filter.is_empty() {
            true
        } else {
            recipe_name
                .to_lowercase()
                .contains(&self.recipe_filter.to_lowercase())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    fn stack(id: u16, count: u32) -> ItemStack {
        ItemStack::new(item(id), count)
    }

    #[test]
    fn open_close_tab_and_closed_guards() {
        let mut inventory = InventoryUiState::new();
        assert!(!inventory.open);
        assert_eq!(inventory.slot_count(), DEFAULT_INVENTORY_SLOTS);

        // Closed inventory rejects slot intents.
        assert_eq!(inventory.click_slot(0), None);
        assert_eq!(inventory.split_slot(0), None);
        assert_eq!(inventory.quick_move_slot(0), None);
        assert_eq!(inventory.favorite_slot(0), None);
        assert_eq!(inventory.trash_slot(0), None);

        assert_eq!(inventory.toggle_open(), UiCommand::ToggleInventory);
        assert!(inventory.open);
        assert_eq!(
            inventory.set_tab(InventoryTab::Crafting),
            UiCommand::SetInventoryTab(InventoryTab::Crafting)
        );
        assert_eq!(inventory.tab, InventoryTab::Crafting);

        inventory.close();
        assert!(!inventory.open);
        inventory.open();
        assert!(inventory.open);

        // Out-of-range slots are rejected.
        assert_eq!(inventory.click_slot(999), None);
        assert_eq!(inventory.trash_slot(999), None);
    }

    #[test]
    fn click_picks_up_places_merges_and_swaps() {
        let mut inventory = InventoryUiState::with_slot_count(4);
        inventory.open();
        assert!(inventory.set_slot_stack(0, Some(stack(1, 10))));

        // Pick up entire stack.
        assert_eq!(
            inventory.click_slot(0),
            Some(UiCommand::SlotClick { slot: 0 })
        );
        assert_eq!(inventory.cursor, Some(stack(1, 10)));
        assert!(inventory.slot(0).unwrap().stack.is_none());

        // Place into an empty slot.
        assert_eq!(
            inventory.click_slot(1),
            Some(UiCommand::SlotClick { slot: 1 })
        );
        assert_eq!(inventory.slot(1).unwrap().stack, Some(stack(1, 10)));
        assert!(inventory.cursor.is_none());

        // Pick up again, then merge same items.
        let _ = inventory.click_slot(1);
        inventory.set_slot_stack(2, Some(stack(1, 80)));
        assert_eq!(
            inventory.click_slot(2),
            Some(UiCommand::SlotClick { slot: 2 })
        );
        assert_eq!(inventory.slot(2).unwrap().stack, Some(stack(1, 90)));
        assert!(inventory.cursor.is_none());

        // Swap different items.
        let _ = inventory.click_slot(2);
        inventory.set_slot_stack(3, Some(stack(2, 7)));
        let _ = inventory.click_slot(3);
        assert_eq!(inventory.slot(3).unwrap().stack, Some(stack(1, 90)));
        assert_eq!(inventory.cursor, Some(stack(2, 7)));
    }

    #[test]
    fn click_merge_respects_max_stack_and_leaves_remainder() {
        let mut inventory = InventoryUiState::with_slot_count(2);
        inventory.open();
        inventory.set_slot_stack(0, Some(stack(1, DEFAULT_MAX_STACK - 3)));
        inventory.set_cursor(Some(stack(1, 10)));
        let _ = inventory.click_slot(0);
        assert_eq!(
            inventory.slot(0).unwrap().stack,
            Some(stack(1, DEFAULT_MAX_STACK))
        );
        assert_eq!(inventory.cursor, Some(stack(1, 7)));
    }

    #[test]
    fn split_slot_only_when_cursor_empty_and_stack_large_enough() {
        let mut inventory = InventoryUiState::with_slot_count(3);
        inventory.open();
        inventory.set_slot_stack(0, Some(stack(4, 10)));

        assert_eq!(
            inventory.split_slot(0),
            Some(UiCommand::SlotSplit { slot: 0 })
        );
        assert_eq!(inventory.cursor, Some(stack(4, 5)));
        assert_eq!(inventory.slot(0).unwrap().stack, Some(stack(4, 5)));

        // Cursor occupied: no local split.
        inventory.set_slot_stack(1, Some(stack(4, 8)));
        let _ = inventory.split_slot(1);
        assert_eq!(inventory.cursor, Some(stack(4, 5)));
        assert_eq!(inventory.slot(1).unwrap().stack, Some(stack(4, 8)));

        // Single item cannot be split onto empty cursor.
        inventory.take_cursor();
        inventory.set_slot_stack(2, Some(stack(5, 1)));
        let _ = inventory.split_slot(2);
        assert!(inventory.cursor.is_none());
        assert_eq!(inventory.slot(2).unwrap().stack, Some(stack(5, 1)));
    }

    #[test]
    fn quick_move_favorite_and_trash_intents() {
        let mut inventory = InventoryUiState::with_slot_count(3);
        inventory.open();
        inventory.set_slot_stack(0, Some(stack(3, 12)));

        // Favorite toggles on an occupied slot.
        assert_eq!(
            inventory.favorite_slot(0),
            Some(UiCommand::SlotFavorite { slot: 0 })
        );
        assert!(inventory.slot(0).unwrap().favorite);
        // Favorite slots are protected from trash.
        assert_eq!(inventory.trash_slot(0), None);
        assert!(inventory.slot(0).unwrap().stack.is_some());

        // Unfavorite and trash.
        let _ = inventory.favorite_slot(0);
        assert!(!inventory.slot(0).unwrap().favorite);
        assert_eq!(
            inventory.trash_slot(0),
            Some(UiCommand::SlotTrash { slot: 0 })
        );
        assert!(inventory.slot(0).unwrap().stack.is_none());

        // Favorite on empty slot is ignored.
        assert_eq!(inventory.favorite_slot(0), None);

        // Quick move clears local slot and emits command.
        inventory.set_slot_stack(1, Some(stack(6, 4)));
        inventory.slot_mut(1).unwrap().favorite = true;
        assert_eq!(
            inventory.quick_move_slot(1),
            Some(UiCommand::SlotQuickMove { slot: 1 })
        );
        assert!(inventory.slot(1).unwrap().stack.is_none());
        assert!(!inventory.slot(1).unwrap().favorite);
    }

    #[test]
    fn recipe_scroll_and_search_filter() {
        let mut inventory = InventoryUiState::new();
        inventory.set_recipe_count(25);
        assert_eq!(inventory.max_recipe_scroll(), 15);

        assert_eq!(
            inventory.scroll_recipes(4),
            UiCommand::ScrollRecipes { offset: 4 }
        );
        assert_eq!(inventory.recipe_scroll, 4);
        assert_eq!(
            inventory.scroll_recipes(100),
            UiCommand::ScrollRecipes { offset: 15 }
        );
        assert_eq!(
            inventory.scroll_recipes(-100),
            UiCommand::ScrollRecipes { offset: 0 }
        );
        assert_eq!(
            inventory.set_recipe_scroll(99),
            UiCommand::ScrollRecipes { offset: 15 }
        );

        // Filter is trimmed, case-insensitive, and resets scroll.
        assert_eq!(
            inventory.set_recipe_scroll(5),
            UiCommand::ScrollRecipes { offset: 5 }
        );
        assert_eq!(
            inventory.set_recipe_filter("  torCH  "),
            UiCommand::SetRecipeFilter {
                query: "torCH".to_string()
            }
        );
        assert_eq!(inventory.recipe_filter, "torCH");
        assert_eq!(inventory.recipe_scroll, 0);
        assert!(inventory.recipe_matches("Torch"));
        assert!(inventory.recipe_matches("Ultra Bright Torch"));
        assert!(!inventory.recipe_matches("Campfire"));

        let _ = inventory.set_recipe_filter("");
        assert!(inventory.recipe_matches("Campfire"));

        // Shrinking recipe count clamps existing scroll.
        let _ = inventory.scroll_recipes(10);
        assert_eq!(inventory.recipe_scroll, 10);
        inventory.set_recipe_count(12);
        assert_eq!(inventory.recipe_scroll, 2);
        inventory.set_recipe_count(5);
        assert_eq!(inventory.recipe_scroll, 0);
        assert_eq!(inventory.max_recipe_scroll(), 0);
    }
}
