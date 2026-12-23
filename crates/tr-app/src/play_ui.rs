//! Shared play and preview UI. Draws and pointer interactions use exactly
//! the same view, including the filtered recipe indices and scroll offset.

use crate::{
    game_driver::{DriverSound, GameDriver, player_center, world_to_tile},
    ui_renderer::{
        CraftingEntryView, CraftingPanelView, FullUiScene, InventoryView, MenuButtonView,
        MenuOverlayView, MinimapView, hit_test_crafting_slot, hit_test_inventory_slot,
        hit_test_menu_button,
    },
};
use tr_core::{IVec2, Rect, Vec2};
use tr_render::software::RgbaImage;
use tr_sim::{
    inventory::{ItemStack, PlayerInventory},
    recipes::CraftingEnvironment,
    session::GameSession,
};
use tr_ui::{
    ButtonAction, ButtonConfig, ControlLayout, MapMode, StickConfig,
    inventory::CRAFTING_VISIBLE_RECIPES,
    map::{MapCellSample, MapDiscoveryGrid, render_minimap_rgba},
    menus::{CursorStack, left_click_slot, right_click_slot},
};

/// Anchor the sticks and action buttons below the inventory and crafting rows.
pub fn touch_layout(viewport: Rect) -> ControlLayout {
    let (w, h) = (viewport.width as f32, viewport.height as f32);
    let scale = (w / 1280.).min(h / 720.);
    let stick = |x| {
        let mut stick = StickConfig::new(Vec2::new(x, h - 126. * scale), 96. * scale);
        stick.deadzone *= scale;
        stick.swipe_up_threshold *= scale;
        stick.swipe_down_threshold *= scale;
        stick
    };
    let button = |action, x: f32, y: f32| ButtonConfig {
        action,
        center: Vec2::new(w - x * scale, h - y * scale),
        radius: 35. * scale,
    };
    let mut layout = ControlLayout {
        move_stick: stick(132. * scale),
        aim_stick: stick(w - 132. * scale),
        buttons: vec![
            button(ButtonAction::Jump, 64., 270.),
            button(ButtonAction::Interact, 157., 279.),
            button(ButtonAction::QuickHeal, 247., 237.),
            button(ButtonAction::Inventory, 292., 150.),
            button(ButtonAction::Map, 294., 61.),
        ],
        ..Default::default()
    };
    layout.sanitize();
    layout
}

#[derive(PartialEq)]
struct OverlayState {
    viewport: Rect,
    mobile: bool,
    paused: bool,
    map: Option<(MapMode, IVec2, u64)>,
    bag: Option<(PlayerInventory, CraftingEnvironment)>,
    pointer: Vec2,
    cursor: Option<ItemStack>,
    scroll: usize,
    selected: usize,
}

pub struct PlayUi {
    discovery: MapDiscoveryGrid,
    center: Option<IVec2>,
    map: RgbaImage,
    entries: Vec<CraftingEntryView>,
    cursor: Option<ItemStack>,
    selected: usize,
    buttons: [MenuButtonView<'static>; 3],
    last: Option<OverlayState>,
}

impl PlayUi {
    pub fn new(session: &GameSession) -> Self {
        Self {
            discovery: MapDiscoveryGrid::new(
                session.world.width() as u32,
                session.world.height() as u32,
            ),
            center: None,
            map: RgbaImage::new(0, 0),
            entries: Vec::new(),
            cursor: None,
            selected: 0,
            buttons: ["Resume", "Inventory", "Map"].map(|label| MenuButtonView {
                label,
                selected: false,
            }),
            last: None,
        }
    }

    /// Update discovery even when the map is closed. Returning false lets
    /// the shell reuse the GPU overlay without another CPU draw or upload.
    pub fn update(&mut self, driver: &mut GameDriver, mobile: bool, pointer: Vec2) -> bool {
        let session = &driver.session;
        let tile = world_to_tile(player_center(session));
        if self.center != Some(tile) {
            self.center = Some(tile);
            for (radius, brightness) in [(44, 100), (40, 180), (36, 255)] {
                self.discovery
                    .reveal_circle(tile.x, tile.y, radius, brightness);
            }
        }
        let inventory = &mut driver.ui.inventory;
        let bag = inventory.open.then(|| {
            (
                session.player.inventory.clone(),
                session.crafting_environment(),
            )
        });
        if let Some((items, env)) = &bag
            && self.last.as_ref().and_then(|state| state.bag.as_ref()) != bag.as_ref()
        {
            self.entries = session
                .recipes
                .available_recipes(items, env)
                .into_iter()
                .map(|recipe_index| {
                    let recipe = &session.recipes.recipes()[recipe_index];
                    CraftingEntryView {
                        recipe_index,
                        output_item: recipe.output_item.get(),
                        output_stack: recipe.output_count,
                        ingredients: recipe
                            .ingredients
                            .iter()
                            .map(|i| (i.item_id.get(), i.count))
                            .collect(),
                        can_craft: true,
                    }
                })
                .collect();
            inventory.set_recipe_count(self.entries.len());
        }
        let offset = inventory.recipe_scroll;
        self.selected = self
            .selected
            .clamp(offset, offset + CRAFTING_VISIBLE_RECIPES - 1)
            .min(self.entries.len().saturating_sub(1));
        let mode = driver.ui.map.mode;
        // Periodically resample stationary views for liquid and terrain edits.
        let map = driver
            .ui
            .map
            .is_visible()
            .then_some((mode, tile, session.tick / 12));
        let state = OverlayState {
            viewport: driver.viewport,
            mobile,
            paused: driver.paused,
            map,
            pointer: if inventory.open || driver.paused {
                pointer
            } else {
                Vec2::ZERO
            },
            cursor: self.cursor,
            bag,
            scroll: offset,
            selected: self.selected,
        };
        if self.last.as_ref() == Some(&state) {
            return false;
        }
        if map.is_some() && self.last.as_ref().and_then(|old| old.map) != map {
            self.map = draw_map(session, mode, tile, &self.discovery);
        }
        self.last = Some(state);
        if driver.paused {
            let v = driver.viewport;
            let hovered = hit_test_menu_button(v.width, v.height, &self.scene(driver), pointer);
            for (index, button) in self.buttons.iter_mut().enumerate() {
                button.selected = hovered == Some(index);
            }
        }
        true
    }

    pub fn scene<'a>(&'a self, driver: &'a GameDriver) -> FullUiScene<'a> {
        let state = self.last.as_ref().expect("update play UI before drawing");
        let inventory = &driver.ui.inventory;
        let mut ui = FullUiScene {
            inventory: inventory.open.then_some(InventoryView {
                inventory: &driver.session.player.inventory,
                cursor_item: self.cursor,
                cursor_screen: state.pointer,
                hovered_slot: None,
                open: true,
            }),
            crafting: inventory.open.then_some(CraftingPanelView {
                entries: &self.entries,
                selected: self.selected,
                scroll_offset: inventory.recipe_scroll,
                open: true,
            }),
            minimap: state.map.map(|(mode, _, _)| MinimapView {
                width: self.map.width,
                height: self.map.height,
                rgba: &self.map.pixels,
                player_norm: Vec2::new(0.5, 0.5),
                fullscreen: mode != MapMode::Minimap,
            }),
            menu: driver.paused.then_some(MenuOverlayView {
                title: "Paused",
                subtitle: "Terraria Rust",
                buttons: &self.buttons,
            }),
            touch_layout: state.mobile.then_some(driver.touch.layout()),
            ..Default::default()
        };
        let v = driver.viewport;
        let hovered = hit_test_inventory_slot(v.width, v.height, &ui, state.pointer);
        if let Some(bag) = &mut ui.inventory {
            bag.hovered_slot = hovered;
        }
        ui
    }

    /// Returns true if the press belongs to the UI and must not reach world input.
    pub fn click(&mut self, driver: &mut GameDriver, pos: Vec2, right: bool) -> bool {
        if self.last.is_none() {
            return false;
        }
        let Rect {
            width: w,
            height: h,
            ..
        } = driver.viewport;
        let view = self.scene(driver);
        if driver.paused {
            if let Some(index) = hit_test_menu_button(w, h, &view, pos) {
                driver.toggle_pause();
                if index == 1 {
                    driver.ui.inventory.open = true;
                    driver.ui.map.set_mode(MapMode::Minimap);
                } else if index == 2 {
                    driver.ui.map.set_mode(MapMode::Fullscreen);
                }
            }
            return true;
        }
        if view.minimap.is_some_and(|map| map.fullscreen) {
            driver.ui.map.set_mode(MapMode::Hidden);
            return true;
        }
        if let Some(index) = hit_test_inventory_slot(w, h, &view, pos) {
            let inv = &mut driver.session.player.inventory;
            let slot = inv
                .slots
                .iter_mut()
                .chain(&mut inv.armor)
                .chain(&mut inv.accessories)
                .nth(index)
                .unwrap();
            click_slot(&mut self.cursor, slot, right);
            driver.sync_hud();
        } else if let Some(index) = hit_test_crafting_slot(w, h, &view, pos) {
            self.selected = index;
            if driver
                .session
                .craft(self.entries[index].recipe_index)
                .is_some()
            {
                driver.trigger_sound(DriverSound::Craft, None);
                driver.sync_hud();
            }
        }
        driver.ui.inventory.open
    }
}

// The menu model has only an ID and count. Carry simulation metadata through
// splits/swaps and return any amount above a catalog stack limit to the cursor.
fn click_slot(held: &mut Option<ItemStack>, slot: &mut Option<ItemStack>, right: bool) {
    let (before, carried) = (*slot, *held);
    if let (Some(a), Some(b)) = (before, carried)
        && a.item_id == b.item_id
        && !a.can_stack_with(&b)
    {
        if !right {
            std::mem::swap(held, slot);
        }
        return;
    }
    let to_ui = |s: ItemStack| tr_ui::ItemStack::new(s.item_id, s.stack.into());
    let mut cursor = CursorStack {
        item: carried.map(to_ui),
    };
    let mut target = before.map(to_ui);
    if right {
        right_click_slot(&mut cursor, &mut target);
    } else {
        left_click_slot(&mut cursor, &mut target);
    }
    let restore = |s: tr_ui::ItemStack, first: Option<ItemStack>, second: Option<ItemStack>| {
        let original = first
            .filter(|stack| stack.item_id == s.item)
            .or(second)
            .unwrap();
        ItemStack {
            stack: s.stack as u16,
            ..original
        }
    };
    *slot = target.map(|s| restore(s, before, carried));
    *held = cursor.item.map(|s| restore(s, carried, before));
    if let Some(stack) = slot
        && stack.stack > stack.max_stack
    {
        let excess = stack.stack - stack.max_stack;
        stack.stack = stack.max_stack;
        held.get_or_insert(ItemStack {
            stack: 0,
            ..carried.unwrap()
        })
        .stack += excess;
    }
}

fn draw_map(
    session: &GameSession,
    mode: MapMode,
    center: IVec2,
    discovery: &MapDiscoveryGrid,
) -> RgbaImage {
    let (width, height, scale) = match mode {
        MapMode::Minimap => (228, 156, 0.35),
        MapMode::Overlay => (384, 216, 0.3),
        _ => (640, 360, 0.5),
    };
    let pixels = render_minimap_rgba(
        width,
        height,
        center,
        scale,
        session.surface_y,
        session.rock_y,
        session.underworld_y,
        discovery,
        |x, y| {
            session
                .world
                .get(IVec2::new(x, y))
                .map_or_else(MapCellSample::default, |cell| MapCellSample {
                    tile: cell.active.map(|id| id.get()),
                    wall: cell.wall.map(|id| id.get()),
                    liquid_kind: cell.liquid_kind as u8,
                    liquid_amount: cell.liquid_amount,
                })
        },
    );
    RgbaImage {
        width,
        height,
        pixels,
    }
}
