//! Presentation state and input translation. The app supplies view data and
//! routes UI commands to the simulation. No platform or GPU dependencies.

pub mod achievements_ui;
pub mod bestiary_ui;
pub mod hud;
pub mod inventory;
pub mod journey_ui;
pub mod map;
pub mod menus;
pub mod settings;
pub mod tooltip;
pub mod touch;

pub use hud::{ActiveBuff, BossBar, DebugOverlay, HeartDisplay, HotbarSlot, HudModel, StarDisplay};
pub use inventory::{InventorySlot, InventoryTab, InventoryUiState, ItemStack};
pub use map::{MapMode, MapState};
pub use settings::{AudioSettings, ControlsSettings, GraphicsSettings, InputMode, Settings};
pub use touch::{
    ButtonAction, ButtonConfig, ButtonState, ControlLayout, InputFrame, StickConfig, StickKind,
    Touch, TouchState,
};

/// An intent produced by UI interactions and routed by the application to the
/// simulation or shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiCommand {
    /// Open or close the inventory panel.
    ToggleInventory,
    /// Switch the active inventory tab.
    SetInventoryTab(inventory::InventoryTab),
    /// Primary click on an inventory slot.
    SlotClick { slot: usize },
    /// Split a slot stack onto the cursor.
    SlotSplit { slot: usize },
    /// Quick-move a stack out of a slot.
    SlotQuickMove { slot: usize },
    /// Toggle the favorite flag on a slot.
    SlotFavorite { slot: usize },
    /// Trash the stack in a slot.
    SlotTrash { slot: usize },
    /// Update the crafting recipe scroll offset.
    ScrollRecipes { offset: usize },
    /// Update the crafting recipe search filter.
    SetRecipeFilter { query: String },
}

/// Aggregated presentation state shared by the desktop and mobile shells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiState {
    /// HUD and status widgets.
    pub hud: hud::HudModel,
    /// Inventory, crafting, chest, and shop panel state.
    pub inventory: inventory::InventoryUiState,
    /// Map view and explored tile state.
    pub map: map::MapState,
    /// Shell settings.
    pub settings: settings::Settings,
    /// Touch layout and gesture state.
    pub touch: touch::TouchState,
    commands: Vec<UiCommand>,
}

impl UiState {
    /// Create default presentation state with no queued commands.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a command for the application to route after presenting a frame.
    pub fn queue(&mut self, command: UiCommand) {
        self.commands.push(command);
    }

    /// Borrow commands queued since the last drain.
    pub fn pending_commands(&self) -> &[UiCommand] {
        &self.commands
    }

    /// Drain queued commands for delivery to the simulation or shell.
    pub fn take_commands(&mut self) -> Vec<UiCommand> {
        std::mem::take(&mut self.commands)
    }

    /// Translate a frame of active contacts into an [`InputFrame`].
    pub fn update_touch(&mut self, touches: &[touch::Touch]) -> touch::InputFrame {
        self.touch.update(touches)
    }

    /// Toggle the inventory panel and queue the resulting command.
    pub fn toggle_inventory(&mut self) -> UiCommand {
        let command = self.inventory.toggle_open();
        self.queue(command.clone());
        command
    }

    /// Switch the inventory tab and queue the resulting command.
    pub fn set_inventory_tab(&mut self, tab: inventory::InventoryTab) -> UiCommand {
        let command = self.inventory.set_tab(tab);
        self.queue(command.clone());
        command
    }

    /// Queue an optional inventory interaction intent. Returns whether a
    /// command was queued.
    pub fn queue_inventory_intent(&mut self, intent: Option<UiCommand>) -> bool {
        if let Some(command) = intent {
            self.queue(command);
            true
        } else {
            false
        }
    }

    /// Update touch overlay opacity in both settings and the control layout,
    /// clamping to `0..=1`.
    pub fn set_touch_opacity(&mut self, opacity: f32) {
        self.settings.set_touch_opacity(opacity);
        self.touch.set_opacity(self.settings.touch_opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_state_routes_inventory_commands() {
        let mut state = UiState::new();
        assert!(state.pending_commands().is_empty());

        assert_eq!(state.toggle_inventory(), UiCommand::ToggleInventory);
        assert!(state.inventory.open);
        assert_eq!(
            state.set_inventory_tab(InventoryTab::Crafting),
            UiCommand::SetInventoryTab(InventoryTab::Crafting)
        );

        // Slot click produces an intent that can be queued directly.
        state
            .inventory
            .set_slot_stack(0, Some(ItemStack::new(tr_core::ItemId::new(1).unwrap(), 5)));
        let intent = state.inventory.click_slot(0);
        assert!(state.queue_inventory_intent(intent));
        assert!(!state.queue_inventory_intent(None));

        let commands = state.take_commands();
        assert_eq!(
            commands,
            vec![
                UiCommand::ToggleInventory,
                UiCommand::SetInventoryTab(InventoryTab::Crafting),
                UiCommand::SlotClick { slot: 0 },
            ]
        );
        assert!(state.pending_commands().is_empty());
    }

    #[test]
    fn ui_state_updates_touch_and_syncs_opacity() {
        let mut state = UiState::new();
        state.set_touch_opacity(5.0);
        assert!((state.settings.touch_opacity - 1.0).abs() < 1e-5);
        assert!((state.touch.layout().opacity - 1.0).abs() < 1e-5);

        state.set_touch_opacity(-1.0);
        assert!(state.settings.touch_opacity.abs() < 1e-5);
        assert!(state.touch.layout().opacity.abs() < 1e-5);

        let frame = state.update_touch(&[Touch {
            id: 1,
            position: tr_core::Vec2::new(110.0, 330.0),
        }]);
        assert!(!frame.layout_editing);
        assert_eq!(state.touch.active_pointer_ids(), vec![1]);
        let frame = state.update_touch(&[Touch {
            id: 1,
            position: tr_core::Vec2::new(200.0, 330.0),
        }]);
        assert!(frame.movement.x > 0.9);
    }

    #[test]
    fn ui_state_aggregates_map_settings_and_hud() {
        let mut state = UiState::new();
        state.map = MapState::new(100, 50);
        state.map.set_mode(MapMode::Overlay);
        assert_eq!(state.map.mode, MapMode::Overlay);
        state.settings.set_input_mode(InputMode::Touch);
        state.settings.validate();
        assert_eq!(state.settings.input_mode, InputMode::Touch);
        state.hud.set_life_and_max(420, 420);
        assert_eq!(state.hud.heart_display().golden_hearts, 1);
    }
}
