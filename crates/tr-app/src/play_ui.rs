//! Shared play and preview UI. Draws and pointer interactions use exactly
//! the same view, including the filtered recipe indices and scroll offset.

use crate::texture_cache::TextureCache;
use crate::{
    game_driver::{DriverSound, GameDriver, player_center, world_to_tile},
    ui_renderer::{
        ChestPanelView, CraftingEntryView, CraftingPanelView, FullUiScene, InventoryView,
        MenuButtonView, MenuOverlayView, MinimapView, NpcShopPanelView, ShopItemView,
        hit_test_chest_slot, hit_test_crafting_slot, hit_test_inventory_slot, hit_test_menu_button,
        hit_test_shop_slot, render_full_ui,
    },
};
use tr_core::{IVec2, NpcId, Rect, Vec2};
use tr_render::software::{RgbaImage, Sprite};
use tr_sim::{
    inventory::{HOTBAR_SLOTS, ItemStack, MAIN_SLOTS, PlayerInventory, TOTAL_INVENTORY_SLOTS},
    npc::NpcAiStyle,
    npc_dialogue::{PrefixCategory, npc_greeting, prefix_stats, reforge_cost_copper},
    recipes::CraftingEnvironment,
    session::GameSession,
    town::{TownBiome, calculate_happiness},
};
use tr_ui::{
    ButtonAction, ButtonConfig, ControlLayout, MapMode, StickConfig,
    inventory::CRAFTING_VISIBLE_RECIPES,
    map::{MapCellSample, MapDiscoveryGrid, render_minimap_rgba},
    menus::{
        AppScreen, ChestPanelState, CursorStack, MenuAction, MenuController, MenuInput,
        NpcActionButton, NpcDialogPanelState, ShopItem, left_click_slot, right_click_slot,
    },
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
    menu: (AppScreen, usize),
    chest: Option<(usize, Vec<Option<ItemStack>>)>,
    dialogue: Option<(String, String, i32)>,
    map: Option<(MapMode, IVec2, u64)>,
    bag: Option<(PlayerInventory, CraftingEnvironment)>,
    pointer: Vec2,
    cursor: Option<ItemStack>,
    scroll: usize,
    selected: usize,
}

/// Operations that require the platform shell (files, world creation or exit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayRequest {
    NewSmallWorld,
    SaveAndQuit,
    Quit,
}

pub struct PlayUi {
    discovery: MapDiscoveryGrid,
    center: Option<IVec2>,
    map: RgbaImage,
    entries: Vec<CraftingEntryView>,
    cursor: Option<ItemStack>,
    selected: usize,
    menu: MenuController,
    world_name: String,
    buttons: Vec<MenuButtonView<'static>>,
    request: Option<PlayRequest>,
    touch_override: Option<bool>,
    chest: ChestPanelState,
    npc: NpcDialogPanelState,
    npc_slot: Option<usize>,
    offers: Vec<ShopItemView>,
    neighbors: Vec<NpcId>,
    biome: TownBiome,
    reforge: Option<(usize, ItemStack, PrefixCategory)>,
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
            menu: MenuController {
                screen: AppScreen::InGame,
                ..Default::default()
            },
            world_name: String::new(),
            buttons: Vec::new(),
            request: None,
            touch_override: None,
            chest: ChestPanelState::default(),
            npc: NpcDialogPanelState::default(),
            npc_slot: None,
            offers: Vec::new(),
            neighbors: Vec::new(),
            biome: TownBiome::Forest,
            reforge: None,
            last: None,
        }
    }

    /// Update discovery even when the map is closed. Returning false lets
    /// the shell reuse the GPU overlay without another CPU draw or upload.
    pub fn update(&mut self, driver: &mut GameDriver, mobile: bool, pointer: Vec2) -> bool {
        if (driver.paused && self.screen() == AppScreen::InGame)
            || (!driver.paused && self.screen() == AppScreen::Pause)
        {
            self.menu.handle_back();
        }
        if self.panel_open() && (!driver.ui.inventory.open || !self.in_reach(&driver.session)) {
            self.close_panel(driver);
        }
        if !driver.ui.inventory.open && !self.stow_cursor(driver) {
            driver.ui.inventory.open = true;
        }
        let mobile = self.touch_enabled(mobile);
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
        if self.screen() != AppScreen::InGame {
            self.refresh_buttons();
            if self
                .last
                .as_ref()
                .is_some_and(|s| s.menu.0 == self.screen() && s.pointer != pointer)
                && let Some(i) = self.menu_hit(driver.viewport, pointer)
            {
                self.menu.selection = i;
                self.refresh_buttons();
            }
        }
        if self.npc.active {
            self.refresh_shop(session);
        }
        let state = OverlayState {
            viewport: driver.viewport,
            mobile,
            menu: (self.screen(), self.menu.selection),
            chest: self
                .chest
                .open_chest
                .map(|i| (i, session.chests[i].items.clone())),
            dialogue: self.npc.active.then(|| {
                (
                    self.npc.npc_name.clone(),
                    self.npc.dialogue.clone(),
                    session.player.vitals.life,
                )
            }),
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
        true
    }

    pub fn scene<'a>(&'a self, driver: &'a GameDriver) -> FullUiScene<'a> {
        let state = self.last.as_ref().expect("update play UI before drawing");
        let inventory = &driver.ui.inventory;
        if self.screen() != AppScreen::InGame {
            return self.menu_scene();
        }
        let mut ui = FullUiScene {
            inventory: inventory.open.then_some(InventoryView {
                inventory: &driver.session.player.inventory,
                cursor_item: self.cursor,
                cursor_screen: state.pointer,
                hovered_slot: None,
                open: true,
            }),
            chest: self
                .chest
                .open_chest
                .and_then(|index| driver.session.chests.get(index))
                .map(|chest| ChestPanelView {
                    title: &self.chest.name,
                    items: &chest.items,
                    open: true,
                }),
            shop: self.npc.active.then_some(NpcShopPanelView {
                npc_name: &self.npc.npc_name,
                dialogue: &self.npc.dialogue,
                items: &self.offers,
                open: true,
            }),
            crafting: (inventory.open && !self.panel_open()).then_some(CraftingPanelView {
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
            menu: None,
            touch_layout: (state.mobile && !self.panel_open()).then_some(driver.touch.layout()),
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
        if self.screen() != AppScreen::InGame {
            if let Some(index) = self.menu_hit(driver.viewport, pos) {
                self.menu.selection = index;
                self.handle_menu_input(driver, MenuInput::Confirm);
            }
            return true;
        }
        if self.last.is_none() {
            self.update(driver, false, pos);
        }
        let Rect {
            width: w,
            height: h,
            ..
        } = driver.viewport;
        let view_was_panel = self.panel_open();
        let view = self.scene(driver);
        if view.minimap.is_some_and(|map| map.fullscreen) {
            driver.ui.map.set_mode(MapMode::Hidden);
            return true;
        }
        if let Some(index) = self.action_hit(driver, pos) {
            self.panel_action(driver, index);
        } else if let Some(index) = hit_test_chest_slot(w, h, &view, pos) {
            if let Some(slot) = self
                .chest
                .open_chest
                .and_then(|i| driver.session.chests.get_mut(i))
                .and_then(|c| c.items.get_mut(index))
            {
                click_slot(&mut self.cursor, slot, right);
            }
        } else if let Some(index) = hit_test_shop_slot(w, h, &view, pos) {
            self.buy(driver, index);
        } else if let Some(index) = hit_test_inventory_slot(w, h, &view, pos) {
            if self.npc.active
                && self.cursor.is_none()
                && index < TOTAL_INVENTORY_SLOTS
                && self.interact_item(driver, index, right)
            {
                return true;
            }
            let inv = &mut driver.session.player.inventory;
            let slot = inv
                .slots
                .iter_mut()
                .chain(&mut inv.armor)
                .chain(&mut inv.accessories)
                .nth(index)
                .unwrap();
            // Equipment records only store one item.
            if index < TOTAL_INVENTORY_SLOTS || self.cursor.is_none_or(|s| s.stack == 1) {
                click_slot(&mut self.cursor, slot, right);
            }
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
        } else if right {
            if self.panel_open() {
                self.close_panel(driver);
                return true;
            }
            if self.interact_world(driver, pos) {
                return true;
            }
        }
        driver.ui.inventory.open || view_was_panel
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

impl PlayUi {
    /// Keep the user's touch preference across world changes.
    pub fn reset_world(&mut self, session: &GameSession) {
        let preference = self.touch_override;
        *self = Self::new(session);
        self.touch_override = preference;
    }

    pub fn screen(&self) -> AppScreen {
        self.menu.screen
    }

    pub fn take_request(&mut self) -> Option<PlayRequest> {
        self.request.take()
    }

    pub fn touch_enabled(&self, mobile: bool) -> bool {
        self.touch_override.unwrap_or(mobile)
    }

    pub fn show_title(&mut self, driver: &mut GameDriver, world_name: &str) {
        self.world_name = world_name.to_owned();
        self.menu.screen = AppScreen::Title;
        self.menu.selection = 0;
        driver.paused = true;
        self.refresh_buttons();
    }

    fn refresh_buttons(&mut self) {
        let labels: &[&str] = match self.screen() {
            AppScreen::Title => &["Play World", "New Small World", "Settings", "Quit"],
            AppScreen::WorldSelect => &["Play", "Back"],
            AppScreen::Settings => &["Toggle Touch Controls", "Back"],
            AppScreen::Pause => &["Resume", "Save & Quit", "Toggle Touch Controls"],
            _ => &[],
        };
        self.buttons.clear();
        self.buttons
            .extend(labels.iter().enumerate().map(|(i, label)| MenuButtonView {
                label,
                selected: i == self.menu.selection,
            }));
    }

    fn menu_scene(&self) -> FullUiScene<'_> {
        let controls = if self.touch_enabled(self.last.as_ref().is_some_and(|s| s.mobile)) {
            "Touch controls on"
        } else {
            "Touch controls off"
        };
        let (title, subtitle) = match self.screen() {
            AppScreen::Title => ("Terraria Rust", "1.4.6.2   /   Release 329"),
            AppScreen::WorldSelect => ("Select World", self.world_name.as_str()),
            AppScreen::Settings => ("Settings", controls),
            _ => ("Paused", controls),
        };
        FullUiScene {
            menu: Some(MenuOverlayView {
                title,
                subtitle,
                buttons: &self.buttons,
            }),
            ..Default::default()
        }
    }

    fn menu_hit(&self, viewport: Rect, pos: Vec2) -> Option<usize> {
        hit_test_menu_button(viewport.width, viewport.height, &self.menu_scene(), pos)
    }

    /// Both pointer activation and keyboard navigation use this transition path.
    pub fn handle_menu_input(&mut self, driver: &mut GameDriver, input: MenuInput) {
        use AppScreen::*;
        let screen = self.screen();
        let i = self.menu.selection;
        let n = self.buttons.len().max(1);
        match input {
            MenuInput::Up => self.menu.selection = (i + n - 1) % n,
            MenuInput::Down => self.menu.selection = (i + 1) % n,
            MenuInput::Back if screen == InGame && self.panel_open() => self.close_panel(driver),
            MenuInput::Back if screen == WorldSelect => self.menu.screen = Title,
            MenuInput::Back => {
                self.menu.handle_back();
            }
            MenuInput::Confirm => match (screen, i) {
                // Play already has a character and one world supplied by the shell.
                (Title, 0) => self.menu.screen = WorldSelect,
                (Title, 1) => self.request = Some(PlayRequest::NewSmallWorld),
                (WorldSelect, 0) => self.menu.screen = InGame,
                (WorldSelect, _) => self.menu.screen = Title,
                (Pause, 2) | (Settings, 0) => {
                    let mobile = self.last.as_ref().is_some_and(|s| s.mobile);
                    self.touch_override = Some(!self.touch_enabled(mobile));
                }
                (Settings, _) => {
                    self.menu.handle_back();
                }
                _ => match self.menu.handle_confirm() {
                    Some(MenuAction::SaveAndExit) => self.request = Some(PlayRequest::SaveAndQuit),
                    Some(MenuAction::QuitApp) => self.request = Some(PlayRequest::Quit),
                    _ => {}
                },
            },
        }
        if self.screen() != screen {
            self.menu.selection = 0;
        }
        driver.paused = self.screen() != InGame;
        self.refresh_buttons();
    }
}

const REACH_SQUARED: f32 = (7. * 16.) * (7. * 16.);

fn chest_center(pos: IVec2) -> Vec2 {
    Vec2::new((pos.x as f32 + 1.) * 16., (pos.y as f32 + 1.) * 16.)
}

fn town_npc(npc: &tr_sim::npc::Npc) -> bool {
    npc.active
        && npc.friendly
        && (npc.ai_style == NpcAiStyle::TownNpc
            || matches!(
                npc.npc_id.get(),
                17..=20 | 22 | 38 | 54 | 107 | 108 | 124 | 160 | 178 | 209 | 228 | 369
            ))
}

impl PlayUi {
    pub fn panel_open(&self) -> bool {
        self.chest.open_chest.is_some() || self.npc.active
    }

    fn in_reach(&self, session: &GameSession) -> bool {
        let target = if let Some(i) = self.chest.open_chest {
            session.chests.get(i).map(|c| chest_center(c.position))
        } else {
            self.npc_slot
                .and_then(|i| session.npcs.get(i))
                .filter(|npc| town_npc(npc) && npc.npc_id == self.npc.npc_id)
                .map(|npc| npc.center())
        };
        session.player.alive
            && target
                .is_some_and(|p| (p - player_center(session)).length_squared() <= REACH_SQUARED)
    }

    /// A chest occupies two tiles in each direction. NPC coordinates are
    /// world pixels, so use the physics body rather than a rounded tile.
    pub fn interact_world(&mut self, driver: &mut GameDriver, screen: Vec2) -> bool {
        if driver.paused || !driver.session.player.alive || self.panel_open() {
            return false;
        }
        let point = driver.camera.screen_to_world(screen);
        let tile = world_to_tile(point);
        let session = &driver.session;
        let center = player_center(session);
        if let Some((index, chest)) = session.chests.iter().enumerate().find(|(_, chest)| {
            Rect::new(chest.position.x, chest.position.y, 2, 2).contains(tile)
                && (chest_center(chest.position) - center).length_squared() <= REACH_SQUARED
        }) {
            self.chest.open(
                index,
                if chest.name.is_empty() {
                    "Chest"
                } else {
                    &chest.name
                },
            );
        } else if let Some(npc) = session.npcs.slots.iter().find(|npc| {
            let delta = point - npc.position;
            town_npc(npc)
                && (npc.center() - center).length_squared() <= REACH_SQUARED
                && (0. ..npc.width).contains(&delta.x)
                && (0. ..npc.height).contains(&delta.y)
        }) {
            let id = npc.npc_id;
            let name = match id.get() {
                17 => "Merchant",
                18 => "Nurse",
                19 => "Arms Dealer",
                20 => "Dryad",
                22 => "Guide",
                38 => "Demolitionist",
                107 => "Goblin Tinkerer",
                108 => "Wizard",
                124 => "Mechanic",
                160 => "Truffle",
                178 => "Steampunker",
                209 => "Cyborg",
                228 => "Witch Doctor",
                _ => "Town NPC",
            };
            self.npc_slot = Some(npc.slot);
            self.biome = town_biome(session);
            self.neighbors = session
                .npcs
                .slots
                .iter()
                .filter(|other| {
                    other.slot != npc.slot
                        && town_npc(other)
                        && (other.center() - npc.center()).length_squared()
                            <= (25. * 16_f32).powi(2)
                })
                .map(|other| other.npc_id)
                .collect();
            let greeting = match id.get() {
                22 => "Pick a material to find recipes.",
                17 => "Need a light? I have torches and rope.",
                _ => npc_greeting(
                    id,
                    self.biome,
                    session.events.day_time,
                    session.events.blood_moon,
                    session.events.progression.is_hardmode(),
                ),
            };
            self.npc = NpcDialogPanelState::open(id, name, greeting);
            self.npc.press_button(if id.get() == 22 {
                NpcActionButton::Crafting
            } else {
                NpcActionButton::Shop
            });
            self.refresh_shop(session);
        } else {
            return false;
        }
        driver.ui.inventory.open = true;
        driver.ui.map.set_mode(MapMode::Minimap);
        true
    }

    /// Stow held items before closing a panel or serializing the session.
    /// Keep any remainder on the cursor if both destinations are full.
    pub fn stow_cursor(&mut self, driver: &mut GameDriver) -> bool {
        if let Some(stack) = self.cursor.take() {
            self.cursor = driver.session.player.inventory.pickup_item(stack);
            if let Some(chest) = self
                .chest
                .open_chest
                .and_then(|i| driver.session.chests.get_mut(i))
            {
                deposit(&mut self.cursor, &mut chest.items);
            }
            driver.sync_hud();
        }
        self.cursor.is_none()
    }

    fn close_panel(&mut self, driver: &mut GameDriver) {
        driver.ui.inventory.open = !self.stow_cursor(driver);
        self.chest.close();
        self.npc.close();
        self.npc_slot = None;
        self.reforge = None;
    }

    fn transfer(&self, session: &mut GameSession, action: PanelAction) {
        let Some(chest) = self
            .chest
            .open_chest
            .and_then(|i| session.chests.get_mut(i))
        else {
            return;
        };
        let inv = &mut session.player.inventory;
        if action == PanelAction::Loot {
            for slot in &mut chest.items {
                if let Some(stack) = slot.take() {
                    *slot = inv.pickup_item(stack);
                }
            }
        } else {
            for (i, slot) in inv.slots[..MAIN_SLOTS].iter_mut().enumerate() {
                let Some(item) = *slot else { continue };
                if item.favorited
                    || (action == PanelAction::Stack
                        && (i < HOTBAR_SLOTS
                            || !chest
                                .items
                                .iter()
                                .flatten()
                                .any(|s| s.item_id == item.item_id && s.prefix == item.prefix)))
                {
                    continue;
                }
                deposit(slot, &mut chest.items);
            }
        }
    }
}

// Use simulation stacks as the single source of truth for prefix, favorite,
// and per-item limits. The UI's generic bulk helpers retain only ID and count.
fn deposit(slot: &mut Option<ItemStack>, chest: &mut [Option<ItemStack>]) {
    let Some(mut item) = slot.take() else { return };
    for stack in chest.iter_mut().flatten() {
        stack.merge_from(&mut item);
        if item.is_empty() {
            return;
        }
    }
    *chest.iter_mut().find(|s| s.is_none()).unwrap_or(slot) = Some(item);
}

fn town_biome(session: &GameSession) -> TownBiome {
    use tr_sim::spawner::BiomeFlags;
    for (flag, biome) in [
        (BiomeFlags::OCEAN, TownBiome::Ocean),
        (BiomeFlags::HALLOW, TownBiome::Hallow),
        (BiomeFlags::MUSHROOM, TownBiome::Mushroom),
        (BiomeFlags::JUNGLE, TownBiome::Jungle),
        (BiomeFlags::SNOW, TownBiome::Snow),
        (BiomeFlags::DESERT, TownBiome::Desert),
    ] {
        if session.current_biome.has(flag) {
            return biome;
        }
    }
    if world_to_tile(player_center(session)).y > session.surface_y {
        TownBiome::Underground
    } else {
        TownBiome::Forest
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelAction {
    Loot,
    Deposit,
    Stack,
    Heal,
    Reforge,
    Shop,
    Craft,
    Close,
}

impl PanelAction {
    fn label(self) -> &'static str {
        match self {
            Self::Loot => "Loot All",
            Self::Deposit => "Deposit All",
            Self::Stack => "Quick Stack",
            Self::Heal => "Heal",
            Self::Reforge => "Reforge",
            Self::Shop => "Shop",
            Self::Craft => "Crafting",
            Self::Close => "Close",
        }
    }
}

impl PlayUi {
    fn actions(&self) -> &'static [PanelAction] {
        use PanelAction::*;
        if self.chest.open_chest.is_some() {
            return &[Loot, Deposit, Stack, Close];
        }
        if !self.npc.active {
            return &[];
        }
        match self.npc.npc_id.get() {
            18 => &[Heal, Close],
            22 => &[Craft, Close],
            107 if !self.npc.shop_open => &[Reforge, Shop, Close],
            107 => &[Reforge, Close],
            _ => &[Close],
        }
    }

    // The renderer supplies a modal menu. Render it in the unused space beside
    // the storage rows, using the same local coordinates for hit testing.
    fn action_rect(&self, driver: &GameDriver) -> Rect {
        let Rect {
            width: w,
            height: h,
            ..
        } = driver.viewport;
        let pitch = (h / 11).min(w / 17).min(56);
        let height = (self.actions().len() as u32 + 3) * 44;
        let space = w.saturating_sub(13 * pitch);
        if space < 180 && h > 11 * pitch + 120 {
            let width = w.min(288);
            return Rect::new(
                ((w - width) / 2) as i32,
                (11 * pitch) as i32,
                width,
                height.min(h - 11 * pitch),
            );
        }
        let width = space.min(288);
        let height = height.min(h * 2 / 3);
        Rect::new(
            (w - 2 * pitch - width) as i32,
            ((h - height) * 2 / 3) as i32,
            width,
            height,
        )
    }

    fn action_scene<'a>(&self, buttons: &'a [MenuButtonView<'a>]) -> FullUiScene<'a> {
        let (title, subtitle) = if self.chest.open_chest.is_some() {
            ("Storage", "Right-click to split")
        } else if self.npc.npc_id.get() == 22 {
            ("Guide", "Select a material")
        } else if !self.npc.shop_open {
            ("Reforge", "Select gear, then reforge")
        } else {
            ("Shop", "Right-click to sell")
        };
        FullUiScene {
            menu: Some(MenuOverlayView {
                title,
                subtitle,
                buttons,
            }),
            ..Default::default()
        }
    }

    fn action_buttons(&self) -> Vec<MenuButtonView<'static>> {
        self.actions()
            .iter()
            .map(|a| MenuButtonView {
                label: a.label(),
                selected: false,
            })
            .collect()
    }

    fn action_hit(&self, driver: &GameDriver, pos: Vec2) -> Option<usize> {
        if !self.panel_open() {
            return None;
        }
        let rect = self.action_rect(driver);
        let local = pos - Vec2::new(rect.x as f32, rect.y as f32);
        hit_test_menu_button(
            rect.width,
            rect.height,
            &self.action_scene(&self.action_buttons()),
            local,
        )
    }

    /// Draw the same overlay for the GPU shell and headless previews.
    pub fn render(
        &self,
        image: &mut RgbaImage,
        cache: &mut TextureCache,
        driver: &GameDriver,
    ) -> std::io::Result<()> {
        let scene = self.scene(driver);
        render_full_ui(image, cache, &scene)?;
        if let Some(inventory) = scene
            .inventory
            .filter(|_| self.panel_open() && scene.minimap.is_none_or(|m| !m.fullscreen))
        {
            let rect = self.action_rect(driver);
            let mut panel = RgbaImage::new(rect.width, rect.height);
            let mut buttons = self.action_buttons();
            if let Some(i) = self.action_hit(driver, inventory.cursor_screen) {
                buttons[i].selected = true;
            }
            render_full_ui(&mut panel, cache, &self.action_scene(&buttons))?;
            image.blit_sprite_tinted(&panel, panel.bounds(), rect, Sprite::default());
        }
        Ok(())
    }

    fn panel_action(&mut self, driver: &mut GameDriver, index: usize) {
        use PanelAction::*;
        let action = self.actions()[index];
        let session = &mut driver.session;
        match action {
            Close => self.close_panel(driver),
            Loot | Deposit | Stack => self.transfer(session, action),
            Heal => {
                self.npc.press_button(NpcActionButton::Heal);
                self.npc.set_dialogue(
                    match session.nurse_heal_player(self.biome, &self.neighbors) {
                        Some(quote) => format!(
                            "Restored {} HP for {} copper.",
                            quote.missing_hp, quote.cost_copper
                        ),
                        None if session.player.vitals.life == session.player.vitals.max_life => {
                            "You look healthy!".into()
                        }
                        None => "Bring more coins for treatment.".into(),
                    },
                );
                self.npc.press_button(NpcActionButton::Shop);
            }
            Craft => {
                self.close_panel(driver);
                driver.ui.inventory.open = true;
            }
            Shop => {
                self.npc.press_button(NpcActionButton::Shop);
                self.npc.set_dialogue("Choose an item to buy.");
                self.reforge = None;
            }
            Reforge => {
                self.npc.press_button(NpcActionButton::Reforge);
                self.offers.clear();
                if let Some((slot, item, category)) = self.reforge.take()
                    && session.player.inventory.slots[slot] == Some(item)
                {
                    if let Some((prefix, cost)) =
                        session.goblin_reforge_slot(slot, category, self.biome, &self.neighbors)
                    {
                        let name = prefix_stats(prefix).map_or("Reforged", |s| s.name);
                        self.npc
                            .set_dialogue(format!("{name}! Paid {cost} copper."));
                    } else {
                        self.npc.set_dialogue("Cannot reforge. Check your coins.");
                    }
                } else {
                    self.npc.set_dialogue("Pick a weapon or accessory.");
                }
            }
        }
        driver.sync_hud();
    }

    fn refresh_shop(&mut self, session: &GameSession) {
        self.npc.player_copper = session.player_copper_balance();
        self.offers.clear();
        if !self.npc.shop_open {
            return;
        }
        self.npc.shop_items.clear();
        for entry in session
            .open_npc_shop(self.npc.npc_id, self.biome, &self.neighbors)
            .entries
        {
            let price = u64::from(entry.base_price_copper);
            self.npc
                .shop_items
                .push(ShopItem::new(entry.item_id, price, price / 5));
            self.offers.push(ShopItemView {
                item_id: entry.item_id.get(),
                price_copper: price,
                affordable: price <= self.npc.player_copper,
            });
        }
    }

    fn buy(&mut self, driver: &mut GameDriver, index: usize) {
        let item = &self.npc.shop_items[index];
        let session = &mut driver.session;
        let ok = session.buy_from_npc(self.npc.npc_id, self.biome, &self.neighbors, item.item, 1);
        self.npc.set_dialogue(if ok {
            format!("Thank you! Paid {} copper.", item.buy_price)
        } else if item.buy_price > session.player_copper_balance() {
            "You need more coins.".into()
        } else {
            "No room for this purchase.".into()
        });
        self.refresh_shop(session);
        driver.sync_hud();
    }

    fn interact_item(&mut self, driver: &mut GameDriver, index: usize, right: bool) -> bool {
        let session = &mut driver.session;
        let Some(item) = session.player.inventory.slots[index] else {
            return false;
        };
        if self.npc.active_action == Some(NpcActionButton::Crafting) {
            let recipes = session.guide_recipes_for_material(item.item_id);
            self.npc.set_dialogue(if let Some(&i) = recipes.first() {
                let recipe = &session.recipes.recipes()[i];
                format!(
                    "{} recipes. Try item #{} using {} ingredients.",
                    recipes.len(),
                    recipe.output_item.get(),
                    recipe.ingredients.len()
                )
            } else {
                "Try wood or gel for a crafting idea.".into()
            });
        } else if self.npc.active_action == Some(NpcActionButton::Reforge) {
            self.reforge = None;
            let target = session
                .catalog()
                .and_then(|c| c.item(item.item_id))
                .and_then(|def| {
                    let category = if def.accessory {
                        PrefixCategory::Accessory
                    } else if def.damage <= 0 {
                        return None;
                    } else if def.mana > 0 {
                        PrefixCategory::Magic
                    } else if def.use_ammo != 0 {
                        PrefixCategory::Ranged
                    } else {
                        PrefixCategory::Melee
                    };
                    Some((category, def.value.max(0) as u32))
                })
                .or_else(|| {
                    matches!(item.item_id.get(), 7 | 3507).then_some((PrefixCategory::Melee, 100))
                });
            if let Some((category, value)) = target.filter(|(_, v)| item.stack == 1 && *v > 0) {
                let mult = calculate_happiness(self.npc.npc_id, self.biome, &self.neighbors)
                    .price_multiplier;
                let cost = reforge_cost_copper(value, item.prefix, mult);
                self.reforge = Some((index, item, category));
                self.npc
                    .set_dialogue(format!("Reforge slot {} for {cost} copper?", index + 1));
            } else {
                self.npc.set_dialogue("That item cannot be reforged.");
            }
        } else if self.npc.shop_open && right {
            self.npc.set_dialogue(match session.sell_to_npc(index, 1.) {
                Some(value) => format!("Sold {} for {value} copper.", item.stack),
                None => "I cannot buy that stack.".into(),
            });
            self.refresh_shop(session);
            driver.sync_hud();
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{ItemId, PrefixId};
    use tr_sim::{
        npc::{Npc, vanilla_template},
        session::ChestData,
        tiles::WorldTiles,
    };

    fn game() -> (PlayUi, GameDriver) {
        let mut session =
            GameSession::from_tiles(WorldTiles::new(100, 80), IVec2::new(50, 32), 36, 48, 70);
        session.player.inventory = PlayerInventory::new();
        let mut ui = PlayUi::new(&session);
        let mut driver = GameDriver::with_viewport(session, Rect::new(0, 0, 1280, 720));
        ui.update(&mut driver, false, Vec2::ZERO);
        (ui, driver)
    }

    fn item(id: u16, count: u16) -> ItemStack {
        ItemStack::new(ItemId::new(id).unwrap(), count, 99)
    }

    fn press_action(ui: &mut PlayUi, driver: &mut GameDriver, index: usize) {
        let rect = ui.action_rect(driver);
        let pos = (rect.y..rect.bottom() as i32)
            .map(|y| Vec2::new(rect.x as f32 + rect.width as f32 / 2., y as f32))
            .find(|&p| ui.action_hit(driver, p) == Some(index))
            .unwrap();
        assert!(ui.click(driver, pos, false));
    }

    #[test]
    fn chest_range_swap_quick_stack_deposit_loot_and_close() {
        let (mut ui, mut driver) = game();
        let mut chest = ChestData::new(IVec2::new(52, 31), "Cabin");
        let mut gear = item(3507, 1);
        gear.prefix = Some(PrefixId::new(15).unwrap());
        chest.items[0] = Some(gear);
        chest.items[1] = Some(item(8, 90));
        driver.session.chests.push(chest);
        let pos = driver
            .camera
            .world_to_screen(Vec2::new(53.5 * 16., 32.5 * 16.));
        assert!(ui.click(&mut driver, pos, true));
        ui.update(&mut driver, false, pos);
        assert_eq!(ui.scene(&driver).chest.unwrap().items.len(), 40);
        assert!(ui.scene(&driver).crafting.is_none());
        let first = Vec2::new(48., 350.);
        let slot = Vec2::new(48., 48.);
        driver.session.player.inventory.slots[0] = Some(item(8, 6));
        ui.click(&mut driver, first, false);
        ui.click(&mut driver, slot, false);
        ui.click(&mut driver, first, false);
        assert_eq!(driver.session.player.inventory.slots[0], Some(gear));
        driver.session.player.inventory.slots[10] = Some(item(8, 12));
        driver.session.player.inventory.slots[11] = Some(item(9, 1));
        press_action(&mut ui, &mut driver, 2);
        assert_eq!(driver.session.chests[0].items[0], Some(item(8, 18)));
        assert_eq!(driver.session.player.inventory.slots[11], Some(item(9, 1)));
        press_action(&mut ui, &mut driver, 1);
        assert_eq!(driver.session.player.inventory.slots[0], None);
        press_action(&mut ui, &mut driver, 0);
        assert!(driver.session.chests[0].items.iter().all(Option::is_none));
        assert!(driver.session.player.inventory.slots.contains(&Some(gear)));
        assert_eq!(
            driver
                .session
                .player
                .inventory
                .count_item(item(8, 1).item_id),
            108
        );
        press_action(&mut ui, &mut driver, 3);
        assert!(!ui.panel_open());
        driver.session.player.body.position = Vec2::ZERO;
        assert!(!ui.click(&mut driver, pos, true));
    }

    fn talk(ui: &mut PlayUi, driver: &mut GameDriver, id: u16) {
        let mut npc = Npc::new(
            vanilla_template(NpcId::new(id).unwrap()),
            driver.session.player.body.position,
        );
        npc.friendly = true;
        let pos = driver.camera.world_to_screen(npc.center());
        driver.session.npcs.spawn(npc).unwrap();
        assert!(ui.click(driver, pos, true));
        ui.update(driver, false, pos);
    }

    #[test]
    fn merchant_buys_and_sells_using_actual_inventory_and_makes_change() {
        let (mut ui, mut driver) = game();
        talk(&mut ui, &mut driver, 17);
        let offer = ui.scene(&driver).shop.unwrap().items[0];
        assert_eq!(offer.item_id, 8);
        assert!(!offer.affordable);
        let torch = Vec2::new(48., 380.);
        ui.click(&mut driver, torch, false);
        assert!(driver.session.player.inventory.slots[0].is_none());
        driver.session.give_player_copper(10_000);
        ui.update(&mut driver, false, torch);
        assert!(ui.scene(&driver).shop.unwrap().items[0].affordable);
        ui.click(&mut driver, torch, false);
        let balance = 10_000 - offer.price_copper;
        assert_eq!(driver.session.player_copper_balance(), balance);
        assert_eq!(
            driver.session.player.inventory.slots[0]
                .unwrap()
                .item_id
                .get(),
            8
        );
        ui.click(&mut driver, Vec2::new(48., 48.), true);
        assert_eq!(driver.session.player_copper_balance(), balance + 10);
        assert!(driver.session.player.inventory.slots[0].is_none());
    }

    #[test]
    fn nurse_and_goblin_charge_only_for_completed_services() {
        let (mut ui, mut driver) = game();
        driver.session.give_player_copper(1000);
        driver.session.player.vitals.life = 60;
        talk(&mut ui, &mut driver, 18);
        press_action(&mut ui, &mut driver, 0);
        assert_eq!(driver.session.player.vitals.life, 100);
        assert_eq!(driver.session.player_copper_balance(), 970);
        ui.handle_menu_input(&mut driver, MenuInput::Back);
        driver.session.npcs.despawn(0);
        driver.session.player.inventory.slots[0] = Some(item(3507, 1));
        talk(&mut ui, &mut driver, 107);
        press_action(&mut ui, &mut driver, 0);
        ui.click(&mut driver, Vec2::new(48., 48.), false);
        assert_eq!(driver.session.player_copper_balance(), 970);
        press_action(&mut ui, &mut driver, 0);
        assert!(
            driver.session.player.inventory.slots[0]
                .unwrap()
                .prefix
                .is_some()
        );
        assert_eq!(driver.session.player_copper_balance(), 937);
    }

    #[test]
    fn keyboard_and_pointer_share_title_world_settings_and_pause_navigation() {
        use MenuInput::*;
        let (mut ui, mut driver) = game();
        ui.show_title(&mut driver, "Test");
        let pos = Vec2::new(640., 324.);
        ui.update(&mut driver, false, pos);
        ui.handle_menu_input(&mut driver, Up);
        ui.update(&mut driver, false, pos);
        assert!(ui.scene(&driver).menu.unwrap().buttons[3].selected);
        ui.handle_menu_input(&mut driver, Up);
        ui.handle_menu_input(&mut driver, Confirm);
        assert_eq!(ui.screen(), AppScreen::Settings);
        ui.handle_menu_input(&mut driver, Confirm);
        assert!(ui.touch_enabled(false));
        ui.handle_menu_input(&mut driver, Back);
        assert!(ui.click(&mut driver, pos, false));
        assert_eq!(ui.screen(), AppScreen::WorldSelect);
        ui.handle_menu_input(&mut driver, Confirm);
        assert!(!driver.paused);
        ui.handle_menu_input(&mut driver, Back);
        assert_eq!(ui.screen(), AppScreen::Pause);
        ui.handle_menu_input(&mut driver, Confirm);
        assert!(!driver.paused);
        for key in [Back, Down, Confirm] {
            ui.handle_menu_input(&mut driver, key);
        }
        assert_eq!(ui.take_request(), Some(PlayRequest::SaveAndQuit));
        assert_eq!(ui.take_request(), None);
    }
}
