//! Slots, item stacks, and useStyle dispatch.

use tr_core::{ItemId, PrefixId};

/// Number of hotbar slots at the start of the main inventory.
pub const HOTBAR_SLOTS: usize = 10;
/// Number of main inventory slots, including the hotbar.
pub const MAIN_SLOTS: usize = 50;
/// Number of dedicated coin slots.
pub const COIN_SLOTS: usize = 4;
/// Number of dedicated ammunition slots.
pub const AMMO_SLOTS: usize = 4;
/// Total number of player inventory slots: main, coins, then ammunition.
pub const TOTAL_INVENTORY_SLOTS: usize = MAIN_SLOTS + COIN_SLOTS + AMMO_SLOTS;
/// Number of armor slots.
pub const ARMOR_SLOTS: usize = 3;
/// Number of accessory slots.
pub const ACCESSORY_SLOTS: usize = 7;
/// Number of dye slots, ordered as armor followed by accessories.
pub const DYE_SLOTS: usize = ARMOR_SLOTS + ACCESSORY_SLOTS;

const COIN_SLOT_START: usize = MAIN_SLOTS;
const AMMO_SLOT_START: usize = MAIN_SLOTS + COIN_SLOTS;

/// Item IDs for the four coin denominations (copper through platinum).
const COIN_ITEM_IDS: [u16; 4] = [71, 72, 73, 74];

/// Known ammunition item IDs used to prefer ammunition slots on pickup.
const AMMO_ITEM_IDS: &[u16] = &[
    40, 41, 45, 46, 47, 48, // arrows
    75, // fallen star
    97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, // bullets
    300, 301, 302, 303, 304, // darts
    530, 531, 532, 533, // solutions
    771, 772, 773, 774, // rockets
];

/// Return whether an item ID is one of the four coin denominations.
pub fn is_coin_item(item_id: ItemId) -> bool {
    COIN_ITEM_IDS.contains(&item_id.get())
}

/// Return whether an item ID is a known ammunition type.
pub fn is_ammo_item(item_id: ItemId) -> bool {
    AMMO_ITEM_IDS.contains(&item_id.get())
}

/// A stack of items occupying a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemStack {
    /// Item identifier.
    pub item_id: ItemId,
    /// Number of items in the stack. Zero means empty.
    pub stack: u16,
    /// Maximum number of items allowed in one stack.
    pub max_stack: u16,
    /// Optional modifier prefix.
    pub prefix: Option<PrefixId>,
    /// Whether the stack is marked as a favorite.
    pub favorited: bool,
}

impl Default for ItemStack {
    fn default() -> Self {
        Self {
            item_id: ItemId::MIN,
            stack: 0,
            max_stack: 0,
            prefix: None,
            favorited: false,
        }
    }
}

impl ItemStack {
    /// Create a non-favorited stack without a prefix.
    pub const fn new(item_id: ItemId, stack: u16, max_stack: u16) -> Self {
        Self {
            item_id,
            stack,
            max_stack,
            prefix: None,
            favorited: false,
        }
    }

    /// Return whether the stack contains no items.
    pub const fn is_empty(&self) -> bool {
        self.stack == 0
    }

    /// Return whether two stacks can be merged.
    ///
    /// Stacks merge only when both are non-empty, share the same item,
    /// prefix, and maximum stack size, and have positive capacity.
    pub fn can_stack_with(&self, other: &Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.item_id == other.item_id
            && self.prefix == other.prefix
            && self.max_stack == other.max_stack
            && self.max_stack > 0
    }

    /// Merge as many items as possible from `other` into `self`.
    ///
    /// Returns the number of items moved. If either stack is favorited, the
    /// merged destination is favorited as well.
    pub fn merge_from(&mut self, other: &mut Self) -> u16 {
        if !self.can_stack_with(other) || self.stack >= self.max_stack {
            return 0;
        }
        let room = self.max_stack - self.stack;
        let moved = room.min(other.stack);
        self.stack += moved;
        other.stack -= moved;
        self.favorited |= other.favorited;
        if other.stack == 0 {
            other.favorited = false;
        }
        moved
    }

    /// Split roughly half of the stack off, leaving the remainder in `self`.
    ///
    /// Returns `None` when the stack has fewer than two items. For odd
    /// stacks, the returned half receives the extra item.
    pub fn split_half(&mut self) -> Option<Self> {
        if self.stack < 2 {
            return None;
        }
        let taken = self.stack.div_ceil(2);
        self.stack -= taken;
        Some(Self {
            stack: taken,
            ..*self
        })
    }

    /// Remove up to `amount` items from the stack and return them.
    ///
    /// Returns `None` when `amount` is zero or the stack is empty.
    pub fn take(&mut self, amount: u16) -> Option<Self> {
        if amount == 0 || self.is_empty() {
            return None;
        }
        let taken = amount.min(self.stack);
        let mut out = *self;
        out.stack = taken;
        self.stack -= taken;
        if self.stack == 0 {
            self.favorited = false;
        }
        Some(out)
    }

    /// Remove the entire stack, leaving `self` empty.
    pub fn take_all(&mut self) -> Option<Self> {
        if self.is_empty() {
            None
        } else {
            let out = *self;
            self.stack = 0;
            self.favorited = false;
            Some(out)
        }
    }

    /// Return whether this stack is a coin denomination.
    pub fn is_coin(&self) -> bool {
        is_coin_item(self.item_id)
    }

    /// Return whether this stack is a known ammunition type.
    pub fn is_ammo(&self) -> bool {
        is_ammo_item(self.item_id)
    }
}

/// Identifies any player inventory, equipment, or trash slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InventorySlotKind {
    /// Main inventory slot `0..MAIN_SLOTS`; `0..HOTBAR_SLOTS` are the hotbar.
    Main(usize),
    /// Coin slot `0..COIN_SLOTS`.
    Coin(usize),
    /// Ammunition slot `0..AMMO_SLOTS`.
    Ammo(usize),
    /// The single trash slot.
    Trash,
    /// Armor slot `0..ARMOR_SLOTS`.
    Armor(usize),
    /// Accessory slot `0..ACCESSORY_SLOTS`.
    Accessory(usize),
    /// Vanity armor slot `0..ARMOR_SLOTS`.
    VanityArmor(usize),
    /// Vanity accessory slot `0..ACCESSORY_SLOTS`.
    VanityAccessory(usize),
    /// Dye slot `0..DYE_SLOTS`.
    Dye(usize),
}

impl InventorySlotKind {
    /// Map an inventory slot kind to its index in `0..TOTAL_INVENTORY_SLOTS`.
    pub const fn inventory_index(self) -> Option<usize> {
        match self {
            Self::Main(index) if index < MAIN_SLOTS => Some(index),
            Self::Coin(index) if index < COIN_SLOTS => Some(COIN_SLOT_START + index),
            Self::Ammo(index) if index < AMMO_SLOTS => Some(AMMO_SLOT_START + index),
            _ => None,
        }
    }

    /// Recover an inventory slot kind from an index in `0..TOTAL_INVENTORY_SLOTS`.
    pub const fn from_inventory_index(index: usize) -> Option<Self> {
        if index < MAIN_SLOTS {
            Some(Self::Main(index))
        } else if index < AMMO_SLOT_START {
            Some(Self::Coin(index - COIN_SLOT_START))
        } else if index < TOTAL_INVENTORY_SLOTS {
            Some(Self::Ammo(index - AMMO_SLOT_START))
        } else {
            None
        }
    }

    /// Return whether the slot kind addresses an existing slot.
    pub const fn is_valid(self) -> bool {
        match self {
            Self::Main(index) => index < MAIN_SLOTS,
            Self::Coin(index) => index < COIN_SLOTS,
            Self::Ammo(index) => index < AMMO_SLOTS,
            Self::Trash => true,
            Self::Armor(index) => index < ARMOR_SLOTS,
            Self::Accessory(index) => index < ACCESSORY_SLOTS,
            Self::VanityArmor(index) => index < ARMOR_SLOTS,
            Self::VanityAccessory(index) => index < ACCESSORY_SLOTS,
            Self::Dye(index) => index < DYE_SLOTS,
        }
    }
}

/// Complete player inventory and equipment slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerInventory {
    /// 58 inventory slots: 50 main, 4 coin, then 4 ammunition.
    pub slots: [Option<ItemStack>; TOTAL_INVENTORY_SLOTS],
    /// The single trash slot.
    pub trash_slot: Option<ItemStack>,
    /// Armor slots.
    pub armor: [Option<ItemStack>; ARMOR_SLOTS],
    /// Accessory slots.
    pub accessories: [Option<ItemStack>; ACCESSORY_SLOTS],
    /// Vanity armor slots.
    pub vanity_armor: [Option<ItemStack>; ARMOR_SLOTS],
    /// Vanity accessory slots.
    pub vanity_accessories: [Option<ItemStack>; ACCESSORY_SLOTS],
    /// Dye slots, ordered as armor followed by accessories.
    pub dye: [Option<ItemStack>; DYE_SLOTS],
    /// Selected hotbar index in `0..HOTBAR_SLOTS`.
    pub selected_hotbar: usize,
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            slots: [None; TOTAL_INVENTORY_SLOTS],
            trash_slot: None,
            armor: [None; ARMOR_SLOTS],
            accessories: [None; ACCESSORY_SLOTS],
            vanity_armor: [None; ARMOR_SLOTS],
            vanity_accessories: [None; ACCESSORY_SLOTS],
            dye: [None; DYE_SLOTS],
            selected_hotbar: 0,
        }
    }
}

impl PlayerInventory {
    /// Create an empty inventory with the first hotbar slot selected.
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrow the raw slot storage for `kind`, or `None` if the slot is invalid.
    pub fn slot_ref(&self, kind: InventorySlotKind) -> Option<&Option<ItemStack>> {
        match kind {
            InventorySlotKind::Trash => Some(&self.trash_slot),
            InventorySlotKind::Armor(index) => self.armor.get(index),
            InventorySlotKind::Accessory(index) => self.accessories.get(index),
            InventorySlotKind::VanityArmor(index) => self.vanity_armor.get(index),
            InventorySlotKind::VanityAccessory(index) => self.vanity_accessories.get(index),
            InventorySlotKind::Dye(index) => self.dye.get(index),
            _ => {
                let index = kind.inventory_index()?;
                self.slots.get(index)
            }
        }
    }

    /// Mutably borrow the raw slot storage for `kind`, or `None` if invalid.
    pub fn slot_mut(&mut self, kind: InventorySlotKind) -> Option<&mut Option<ItemStack>> {
        match kind {
            InventorySlotKind::Trash => Some(&mut self.trash_slot),
            InventorySlotKind::Armor(index) => self.armor.get_mut(index),
            InventorySlotKind::Accessory(index) => self.accessories.get_mut(index),
            InventorySlotKind::VanityArmor(index) => self.vanity_armor.get_mut(index),
            InventorySlotKind::VanityAccessory(index) => self.vanity_accessories.get_mut(index),
            InventorySlotKind::Dye(index) => self.dye.get_mut(index),
            _ => {
                let index = kind.inventory_index()?;
                self.slots.get_mut(index)
            }
        }
    }

    /// Borrow the occupied stack in `kind`, if any.
    pub fn slot(&self, kind: InventorySlotKind) -> Option<&ItemStack> {
        self.slot_ref(kind)?.as_ref()
    }

    /// Mutably borrow the occupied stack in `kind`, if any.
    pub fn slot_item_mut(&mut self, kind: InventorySlotKind) -> Option<&mut ItemStack> {
        self.slot_mut(kind)?.as_mut()
    }

    /// Replace the contents of `kind`. Empty stacks are normalized to `None`.
    pub fn set_slot(&mut self, kind: InventorySlotKind, stack: Option<ItemStack>) -> bool {
        let Some(slot) = self.slot_mut(kind) else {
            return false;
        };
        *slot = stack.filter(|stack| !stack.is_empty());
        true
    }

    /// Remove and return the stack in `kind`, leaving the slot empty.
    pub fn take_slot(&mut self, kind: InventorySlotKind) -> Option<ItemStack> {
        self.slot_mut(kind)?.take()
    }

    /// Select a hotbar slot, clamping the index to `0..HOTBAR_SLOTS`.
    pub fn select_hotbar(&mut self, index: usize) -> usize {
        self.selected_hotbar = index.min(HOTBAR_SLOTS - 1);
        self.selected_hotbar
    }

    /// Alias for [`Self::select_hotbar`].
    pub fn set_selected_hotbar(&mut self, index: usize) -> usize {
        self.select_hotbar(index)
    }

    /// Cycle the selected hotbar slot by `delta`, wrapping around.
    pub fn cycle_hotbar(&mut self, delta: i32) -> usize {
        let current = self.selected_hotbar.min(HOTBAR_SLOTS - 1) as i64;
        let count = HOTBAR_SLOTS as i64;
        let next = (current + i64::from(delta)).rem_euclid(count);
        self.selected_hotbar = next as usize;
        self.selected_hotbar
    }

    /// Borrow the currently selected hotbar stack, if any.
    pub fn selected_item(&self) -> Option<&ItemStack> {
        let index = self.selected_hotbar.min(HOTBAR_SLOTS - 1);
        self.slots.get(index)?.as_ref()
    }

    /// Add a stack to the inventory, returning any remainder that did not fit.
    ///
    /// Existing partial stacks are merged first in deterministic slot order,
    /// then empty slots are filled. Coins prefer coin slots and known
    /// ammunition prefers ammunition slots before falling back to the main
    /// inventory. Normal items only use main inventory slots.
    pub fn pickup_item(&mut self, stack: ItemStack) -> Option<ItemStack> {
        let mut remaining = stack;
        if remaining.is_empty() {
            return None;
        }
        if remaining.max_stack == 0 {
            return Some(remaining);
        }

        let mut order = [0usize; TOTAL_INVENTORY_SLOTS];
        let mut order_len = 0usize;
        if remaining.is_coin() {
            for index in COIN_SLOT_START..AMMO_SLOT_START {
                order[order_len] = index;
                order_len += 1;
            }
            for index in 0..MAIN_SLOTS {
                order[order_len] = index;
                order_len += 1;
            }
        } else if remaining.is_ammo() {
            for index in AMMO_SLOT_START..TOTAL_INVENTORY_SLOTS {
                order[order_len] = index;
                order_len += 1;
            }
            for index in 0..MAIN_SLOTS {
                order[order_len] = index;
                order_len += 1;
            }
        } else {
            for index in 0..MAIN_SLOTS {
                order[order_len] = index;
                order_len += 1;
            }
        }

        // Merge into existing partial stacks first.
        for &index in &order[..order_len] {
            if remaining.is_empty() {
                return None;
            }
            let Some(existing) = self.slots[index].as_mut() else {
                continue;
            };
            if existing.can_stack_with(&remaining) {
                existing.merge_from(&mut remaining);
            }
        }
        if remaining.is_empty() {
            return None;
        }

        // Fill empty slots, splitting oversized incoming stacks as needed.
        while !remaining.is_empty() {
            let Some(index) = order[..order_len]
                .iter()
                .copied()
                .find(|&index| self.slots[index].is_none())
            else {
                break;
            };
            let place = remaining.stack.min(remaining.max_stack);
            let mut placed = remaining;
            placed.stack = place;
            self.slots[index] = Some(placed);
            remaining.stack -= place;
        }

        if remaining.is_empty() {
            None
        } else {
            Some(remaining)
        }
    }

    /// Swap the contents of two slots. Returns `false` for invalid slots or
    /// when a favorited stack would be moved into the trash slot.
    pub fn swap_slots(&mut self, a: InventorySlotKind, b: InventorySlotKind) -> bool {
        if !a.is_valid() || !b.is_valid() {
            return false;
        }
        if a == b {
            return true;
        }
        if a == InventorySlotKind::Trash && self.slot(b).is_some_and(|stack| stack.favorited) {
            return false;
        }
        if b == InventorySlotKind::Trash && self.slot(a).is_some_and(|stack| stack.favorited) {
            return false;
        }
        let a_stack = self.take_slot(a);
        let b_stack = self.take_slot(b);
        self.set_slot(a, b_stack);
        self.set_slot(b, a_stack);
        true
    }

    /// Split roughly half of the stack in `kind` off and return the removed
    /// half. The original slot keeps the remainder.
    pub fn split_stack(&mut self, kind: InventorySlotKind) -> Option<ItemStack> {
        let stack = self.slot_mut(kind)?.as_mut()?;
        stack.split_half()
    }

    /// Split roughly half of the stack in `from` into the empty slot `to`.
    pub fn split_stack_into(&mut self, from: InventorySlotKind, to: InventorySlotKind) -> bool {
        if from == to || !from.is_valid() || !to.is_valid() {
            return false;
        }
        if self.slot_ref(to).is_none_or(|slot| slot.is_some()) {
            return false;
        }
        if to == InventorySlotKind::Trash && self.slot(from).is_some_and(|stack| stack.favorited) {
            return false;
        }
        let Some(half) = self.split_stack(from) else {
            return false;
        };
        self.set_slot(to, Some(half))
    }

    /// Count all items with `id` across the 58 inventory slots.
    pub fn count_item(&self, id: ItemId) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|stack| stack.item_id == id)
            .map(|stack| u32::from(stack.stack))
            .sum()
    }

    /// Consume `amount` items with `id` from the inventory atomically.
    ///
    /// Returns `false` without mutating any slot when fewer than `amount`
    /// items are present. Consuming zero items always succeeds.
    pub fn consume_item(&mut self, id: ItemId, amount: u32) -> bool {
        if amount == 0 {
            return true;
        }
        if self.count_item(id) < amount {
            return false;
        }
        let mut remaining = amount;
        for slot in &mut self.slots {
            let Some(stack) = slot.as_mut() else {
                continue;
            };
            if stack.item_id != id || stack.stack == 0 {
                continue;
            }
            let take = u32::from(stack.stack).min(remaining) as u16;
            stack.stack -= take;
            remaining -= u32::from(take);
            let emptied = stack.stack == 0;
            if emptied {
                *slot = None;
            }
            if remaining == 0 {
                break;
            }
        }
        true
    }

    /// Toggle the favorite flag of an occupied slot. Returns `false` for an
    /// invalid or empty slot.
    pub fn toggle_favorite(&mut self, kind: InventorySlotKind) -> bool {
        let Some(stack) = self.slot_mut(kind).and_then(Option::as_mut) else {
            return false;
        };
        stack.favorited = !stack.favorited;
        true
    }

    /// Move the stack in `kind` into the trash slot, discarding any previous
    /// trash. Favorited stacks are protected and return `false`.
    pub fn trash_slot(&mut self, kind: InventorySlotKind) -> bool {
        if !kind.is_valid() {
            return false;
        }
        if kind == InventorySlotKind::Trash {
            let Some(stack) = self.trash_slot.as_ref() else {
                return false;
            };
            if stack.favorited {
                return false;
            }
            self.trash_slot = None;
            return true;
        }
        let Some(stack) = self.slot(kind) else {
            return false;
        };
        if stack.favorited {
            return false;
        }
        let stack = self.take_slot(kind);
        self.trash_slot = stack;
        true
    }

    /// Move non-favorited inventory stacks into `chest`.
    ///
    /// Existing partial chest stacks are merged first, then empty chest slots
    /// are filled in order. Returns the total number of items moved. Favorited
    /// player stacks are never moved.
    pub fn quick_stack_into(&mut self, chest: &mut [Option<ItemStack>]) -> u32 {
        let mut moved_total = 0u32;
        for slot in &mut self.slots {
            let Some(mut stack) = slot.take() else {
                continue;
            };
            if stack.is_empty() {
                continue;
            }
            if stack.favorited || stack.max_stack == 0 {
                *slot = Some(stack);
                continue;
            }
            let original = u32::from(stack.stack);

            // Merge into existing partial chest stacks first.
            for chest_slot in chest.iter_mut() {
                if stack.is_empty() {
                    break;
                }
                let Some(existing) = chest_slot.as_mut() else {
                    continue;
                };
                if existing.can_stack_with(&stack) {
                    existing.merge_from(&mut stack);
                }
            }

            // Then fill empty chest slots.
            while !stack.is_empty() {
                let Some(empty_slot) = chest.iter_mut().find(|slot| slot.is_none()) else {
                    break;
                };
                let place = stack.stack.min(stack.max_stack);
                let mut placed = stack;
                placed.stack = place;
                *empty_slot = Some(placed);
                stack.stack -= place;
            }

            let remaining = u32::from(stack.stack);
            moved_total += original - remaining;
            if !stack.is_empty() {
                *slot = Some(stack);
            }
        }
        moved_total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    fn prefix(id: u8) -> PrefixId {
        PrefixId::new(id).unwrap()
    }

    fn stack(id: u16, count: u16, max_stack: u16) -> ItemStack {
        ItemStack::new(item(id), count, max_stack)
    }

    #[test]
    fn constants_match_terraria_layout() {
        assert_eq!(HOTBAR_SLOTS, 10);
        assert_eq!(MAIN_SLOTS, 50);
        assert_eq!(COIN_SLOTS, 4);
        assert_eq!(AMMO_SLOTS, 4);
        assert_eq!(TOTAL_INVENTORY_SLOTS, 58);
        assert_eq!(ARMOR_SLOTS, 3);
        assert_eq!(ACCESSORY_SLOTS, 7);
        assert_eq!(DYE_SLOTS, 10);
    }

    #[test]
    fn item_stack_helpers_merge_split_and_take() {
        let mut a = stack(1, 60, 100);
        let mut b = stack(1, 50, 100);
        assert!(!a.is_empty());
        assert!(a.can_stack_with(&b));
        assert_eq!(a.merge_from(&mut b), 40);
        assert_eq!(a.stack, 100);
        assert_eq!(b.stack, 10);
        assert_eq!(a.merge_from(&mut b), 0);
        assert_eq!(b.stack, 10);

        let mut different_prefix = stack(1, 10, 100);
        different_prefix.prefix = Some(prefix(1));
        assert!(!a.can_stack_with(&different_prefix));
        assert_eq!(a.merge_from(&mut different_prefix), 0);

        let different_item = stack(2, 10, 100);
        assert!(!a.can_stack_with(&different_item));

        let mut empty = stack(1, 0, 100);
        assert!(empty.is_empty());
        assert!(!empty.can_stack_with(&b));
        assert_eq!(empty.merge_from(&mut b), 0);

        let mut favorite = stack(1, 10, 100);
        favorite.favorited = true;
        let mut normal = stack(1, 10, 100);
        assert_eq!(favorite.merge_from(&mut normal), 10);
        assert!(favorite.favorited);
        assert_eq!(favorite.stack, 20);

        let mut odd = stack(4, 5, 999);
        let half = odd.split_half().unwrap();
        assert_eq!(half.stack, 3);
        assert_eq!(odd.stack, 2);
        assert_eq!(half.item_id, odd.item_id);
        assert_eq!(half.max_stack, odd.max_stack);

        let mut single = stack(4, 1, 999);
        assert!(single.split_half().is_none());
        assert_eq!(single.stack, 1);

        let mut source = stack(5, 10, 999);
        let taken = source.take(4).unwrap();
        assert_eq!(taken.stack, 4);
        assert_eq!(source.stack, 6);
        assert!(source.take(0).is_none());
        let rest = source.take(99).unwrap();
        assert_eq!(rest.stack, 6);
        assert!(source.is_empty());
        assert!(source.take(1).is_none());
    }

    #[test]
    fn pickup_merges_partial_stacks_before_empty_slots() {
        let mut inventory = PlayerInventory::new();
        inventory.slots[5] = Some(stack(1, 90, 100));
        let remainder = inventory.pickup_item(stack(1, 20, 100));
        assert!(remainder.is_none());
        assert_eq!(inventory.slots[5].unwrap().stack, 100);
        assert_eq!(inventory.slots[0].unwrap().stack, 10);
    }

    #[test]
    fn pickup_returns_remainder_when_inventory_is_full() {
        let mut inventory = PlayerInventory::new();
        for slot in &mut inventory.slots[..MAIN_SLOTS] {
            *slot = Some(stack(1, 100, 100));
        }
        let remainder = inventory.pickup_item(stack(1, 25, 100)).unwrap();
        assert_eq!(remainder.stack, 25);
        assert_eq!(inventory.count_item(item(1)), 5000);
    }

    #[test]
    fn pickup_prefers_coin_and_ammo_slots() {
        let mut inventory = PlayerInventory::new();
        let remainder = inventory.pickup_item(stack(71, 50, 100));
        assert!(remainder.is_none());
        assert_eq!(inventory.slots[MAIN_SLOTS].unwrap().stack, 50);
        assert!(inventory.slots[0].is_none());

        let remainder = inventory.pickup_item(stack(40, 30, 999));
        assert!(remainder.is_none());
        assert_eq!(inventory.slots[MAIN_SLOTS + COIN_SLOTS].unwrap().stack, 30);
        assert!(inventory.slots[0].is_none());

        // Coin slots full: coins fall back to the main inventory.
        for index in 0..COIN_SLOTS {
            inventory.slots[MAIN_SLOTS + index] = Some(stack(72, 100, 100));
        }
        let remainder = inventory.pickup_item(stack(71, 10, 100));
        assert!(remainder.is_none());
        assert_eq!(inventory.slots[0].unwrap().stack, 10);
    }

    #[test]
    fn normal_items_do_not_use_coin_or_ammo_slots() {
        let mut inventory = PlayerInventory::new();
        for slot in &mut inventory.slots[..MAIN_SLOTS] {
            *slot = Some(stack(1, 100, 100));
        }
        let remainder = inventory.pickup_item(stack(2, 5, 100)).unwrap();
        assert_eq!(remainder.stack, 5);
        assert!(inventory.slots[MAIN_SLOTS..].iter().all(Option::is_none));
    }

    #[test]
    fn pickup_splits_oversized_incoming_stack_across_slots() {
        let mut inventory = PlayerInventory::new();
        let remainder = inventory.pickup_item(stack(3, 250, 100));
        assert!(remainder.is_none());
        assert_eq!(inventory.slots[0].unwrap().stack, 100);
        assert_eq!(inventory.slots[1].unwrap().stack, 100);
        assert_eq!(inventory.slots[2].unwrap().stack, 50);
    }

    #[test]
    fn swap_slots_swaps_inventory_equipment_and_trash() {
        let mut inventory = PlayerInventory::new();
        inventory.slots[0] = Some(stack(1, 10, 999));
        inventory.armor[0] = Some(stack(2, 1, 1));
        assert!(inventory.swap_slots(InventorySlotKind::Main(0), InventorySlotKind::Armor(0)));
        assert_eq!(inventory.slots[0].unwrap().item_id, item(2));
        assert_eq!(inventory.armor[0].unwrap().item_id, item(1));

        assert!(inventory.swap_slots(InventorySlotKind::Main(0), InventorySlotKind::Trash));
        assert!(inventory.slots[0].is_none());
        assert_eq!(inventory.trash_slot.unwrap().item_id, item(2));

        assert!(!inventory.swap_slots(InventorySlotKind::Main(999), InventorySlotKind::Main(0)));
        assert!(!inventory.swap_slots(InventorySlotKind::Coin(4), InventorySlotKind::Main(0)));
        assert!(inventory.swap_slots(InventorySlotKind::Main(0), InventorySlotKind::Main(0)));
    }

    #[test]
    fn swap_slots_protects_favorited_items_from_trash() {
        let mut inventory = PlayerInventory::new();
        let mut favorite = stack(1, 10, 999);
        favorite.favorited = true;
        inventory.slots[0] = Some(favorite);
        assert!(!inventory.swap_slots(InventorySlotKind::Main(0), InventorySlotKind::Trash));
        assert_eq!(inventory.slots[0].unwrap().stack, 10);
        assert!(inventory.trash_slot.is_none());
    }

    #[test]
    fn split_stack_returns_half_and_leaves_remainder() {
        let mut inventory = PlayerInventory::new();
        inventory.slots[0] = Some(stack(4, 10, 999));
        let half = inventory.split_stack(InventorySlotKind::Main(0)).unwrap();
        assert_eq!(half.stack, 5);
        assert_eq!(inventory.slots[0].unwrap().stack, 5);

        inventory.slots[1] = Some(stack(4, 1, 999));
        assert!(inventory.split_stack(InventorySlotKind::Main(1)).is_none());
        assert!(inventory.split_stack(InventorySlotKind::Main(2)).is_none());
        assert!(
            inventory
                .split_stack(InventorySlotKind::Main(999))
                .is_none()
        );

        inventory.slots[2] = Some(stack(4, 8, 999));
        assert!(inventory.split_stack_into(InventorySlotKind::Main(2), InventorySlotKind::Main(3)));
        assert_eq!(inventory.slots[2].unwrap().stack, 4);
        assert_eq!(inventory.slots[3].unwrap().stack, 4);
        assert!(
            !inventory.split_stack_into(InventorySlotKind::Main(2), InventorySlotKind::Main(3))
        );
    }

    #[test]
    fn consume_item_is_atomic_and_counts_across_slots() {
        let mut inventory = PlayerInventory::new();
        inventory.slots[0] = Some(stack(1, 5, 999));
        inventory.slots[1] = Some(stack(2, 7, 999));
        inventory.slots[MAIN_SLOTS + 1] = Some(stack(1, 10, 999));
        assert_eq!(inventory.count_item(item(1)), 15);
        assert_eq!(inventory.count_item(item(2)), 7);
        assert_eq!(inventory.count_item(item(3)), 0);

        let before = inventory.clone();
        assert!(!inventory.consume_item(item(1), 16));
        assert_eq!(inventory, before);

        assert!(inventory.consume_item(item(1), 12));
        assert!(inventory.slots[0].is_none());
        assert_eq!(inventory.slots[MAIN_SLOTS + 1].unwrap().stack, 3);
        assert_eq!(inventory.count_item(item(1)), 3);

        let before = inventory.clone();
        assert!(inventory.consume_item(item(1), 0));
        assert_eq!(inventory, before);
    }

    #[test]
    fn toggle_favorite_and_trash_slot_protection() {
        let mut inventory = PlayerInventory::new();
        assert!(!inventory.toggle_favorite(InventorySlotKind::Main(0)));
        assert!(!inventory.toggle_favorite(InventorySlotKind::Main(999)));
        inventory.slots[0] = Some(stack(1, 10, 999));
        assert!(inventory.toggle_favorite(InventorySlotKind::Main(0)));
        assert!(inventory.slots[0].unwrap().favorited);
        assert!(!inventory.trash_slot(InventorySlotKind::Main(0)));
        assert!(inventory.slots[0].is_some());

        assert!(inventory.toggle_favorite(InventorySlotKind::Main(0)));
        assert!(!inventory.slots[0].unwrap().favorited);
        assert!(inventory.trash_slot(InventorySlotKind::Main(0)));
        assert!(inventory.slots[0].is_none());
        assert_eq!(inventory.trash_slot.unwrap().stack, 10);

        inventory.slots[1] = Some(stack(2, 3, 999));
        assert!(inventory.trash_slot(InventorySlotKind::Main(1)));
        assert_eq!(inventory.trash_slot.unwrap().item_id, item(2));
        assert_eq!(inventory.trash_slot.unwrap().stack, 3);

        assert!(!inventory.trash_slot(InventorySlotKind::Main(0)));
        assert!(!inventory.trash_slot(InventorySlotKind::Main(999)));
    }

    #[test]
    fn quick_stack_into_moves_non_favorited_items_and_protects_favorites() {
        let mut inventory = PlayerInventory::new();
        let mut favorite = stack(1, 20, 999);
        favorite.favorited = true;
        inventory.slots[0] = Some(favorite);
        inventory.slots[1] = Some(stack(2, 30, 100));
        inventory.slots[2] = Some(stack(3, 15, 999));

        let mut chest = [None; 4];
        chest[0] = Some(stack(2, 80, 100));

        let moved = inventory.quick_stack_into(&mut chest);
        assert_eq!(moved, 45);
        assert_eq!(inventory.slots[0].unwrap().stack, 20);
        assert!(inventory.slots[0].unwrap().favorited);
        assert!(inventory.slots[1].is_none());
        assert!(inventory.slots[2].is_none());
        assert_eq!(chest[0].unwrap().stack, 100);
        assert_eq!(chest[1].unwrap().stack, 10);
        assert_eq!(chest[2].unwrap().stack, 15);
    }

    #[test]
    fn quick_stack_into_leaves_remainder_when_chest_is_full() {
        let mut inventory = PlayerInventory::new();
        inventory.slots[0] = Some(stack(1, 30, 100));
        let mut chest = [Some(stack(2, 1, 1)), Some(stack(3, 1, 1))];
        let moved = inventory.quick_stack_into(&mut chest);
        assert_eq!(moved, 0);
        assert_eq!(inventory.slots[0].unwrap().stack, 30);

        let mut chest = [Some(stack(1, 90, 100)), Some(stack(2, 1, 1))];
        let moved = inventory.quick_stack_into(&mut chest);
        assert_eq!(moved, 10);
        assert_eq!(inventory.slots[0].unwrap().stack, 20);
        assert_eq!(chest[0].unwrap().stack, 100);
    }

    #[test]
    fn hotbar_selection_clamps_and_cycles() {
        let mut inventory = PlayerInventory::new();
        assert_eq!(inventory.selected_hotbar, 0);
        inventory.slots[0] = Some(stack(1, 10, 999));
        inventory.slots[9] = Some(stack(2, 20, 999));

        assert_eq!(inventory.select_hotbar(5), 5);
        assert_eq!(inventory.selected_hotbar, 5);
        assert_eq!(inventory.select_hotbar(99), HOTBAR_SLOTS - 1);
        assert_eq!(inventory.selected_hotbar, 9);
        assert_eq!(inventory.selected_item().unwrap().item_id, item(2));
        assert_eq!(inventory.set_selected_hotbar(usize::MAX), 9);
        assert_eq!(inventory.select_hotbar(0), 0);
        assert_eq!(inventory.selected_item().unwrap().item_id, item(1));

        assert_eq!(inventory.cycle_hotbar(-1), 9);
        assert_eq!(inventory.cycle_hotbar(1), 0);
        assert_eq!(inventory.cycle_hotbar(100), 0);

        inventory.selected_hotbar = 999;
        assert_eq!(inventory.selected_item().unwrap().item_id, item(2));
    }

    #[test]
    fn slot_kind_mapping_and_equipment_slots() {
        assert_eq!(InventorySlotKind::Main(0).inventory_index(), Some(0));
        assert_eq!(InventorySlotKind::Main(49).inventory_index(), Some(49));
        assert_eq!(InventorySlotKind::Main(50).inventory_index(), None);
        assert_eq!(InventorySlotKind::Coin(0).inventory_index(), Some(50));
        assert_eq!(InventorySlotKind::Coin(3).inventory_index(), Some(53));
        assert_eq!(InventorySlotKind::Coin(4).inventory_index(), None);
        assert_eq!(InventorySlotKind::Ammo(0).inventory_index(), Some(54));
        assert_eq!(InventorySlotKind::Ammo(3).inventory_index(), Some(57));
        assert_eq!(InventorySlotKind::Ammo(4).inventory_index(), None);
        assert_eq!(InventorySlotKind::Trash.inventory_index(), None);

        for index in 0..TOTAL_INVENTORY_SLOTS {
            let kind = InventorySlotKind::from_inventory_index(index).unwrap();
            assert_eq!(kind.inventory_index(), Some(index));
        }
        assert!(InventorySlotKind::from_inventory_index(TOTAL_INVENTORY_SLOTS).is_none());

        let mut inventory = PlayerInventory::new();
        assert!(inventory.set_slot(InventorySlotKind::Armor(0), Some(stack(1, 1, 1))));
        assert!(inventory.set_slot(InventorySlotKind::Accessory(6), Some(stack(2, 1, 1))));
        assert!(inventory.set_slot(InventorySlotKind::VanityArmor(2), Some(stack(3, 1, 1))));
        assert!(inventory.set_slot(InventorySlotKind::VanityAccessory(6), Some(stack(4, 1, 1))));
        assert!(inventory.set_slot(InventorySlotKind::Dye(9), Some(stack(5, 1, 1))));
        assert!(!inventory.set_slot(InventorySlotKind::Armor(3), Some(stack(1, 1, 1))));
        assert!(!inventory.set_slot(InventorySlotKind::Accessory(7), Some(stack(1, 1, 1))));
        assert!(!inventory.set_slot(InventorySlotKind::VanityArmor(3), Some(stack(1, 1, 1))));
        assert!(!inventory.set_slot(InventorySlotKind::VanityAccessory(7), Some(stack(1, 1, 1))));
        assert!(!inventory.set_slot(InventorySlotKind::Dye(10), Some(stack(1, 1, 1))));
        assert_eq!(
            inventory.slot(InventorySlotKind::Armor(0)).unwrap().item_id,
            item(1)
        );
        assert_eq!(
            inventory.slot(InventorySlotKind::Dye(9)).unwrap().item_id,
            item(5)
        );
        assert!(inventory.slot(InventorySlotKind::Armor(3)).is_none());

        assert!(inventory.set_slot(InventorySlotKind::Main(0), Some(stack(1, 0, 999))));
        assert!(inventory.slots[0].is_none());
    }
}
