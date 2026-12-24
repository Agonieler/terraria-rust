//! Shared play and preview UI. Draws and pointer interactions use exactly
//! the same view, including the filtered recipe indices and scroll offset.

use crate::{
    game_driver::{DriverSound, GameDriver, player_center, world_to_tile},
    mod_bridge::ActiveModHost,
    save_manager::SaveManager,
    texture_cache::TextureCache,
    ui_renderer::*,
    ui_screens::{
        MOD_ROWS, ModRow, ScreenHit, ScreenRenderContext, WorkshopView, hit_test_screen,
        render_screen_with_mods,
    },
};
use std::path::{Path, PathBuf};
use tr_core::{Color, IVec2, ItemId, NpcId, Rect, Vec2};
use tr_render::software::RgbaImage;
use tr_sim::{
    achievements::ResearchCategory,
    combat::DifficultyMode,
    inventory::{HOTBAR_SLOTS, ItemStack, MAIN_SLOTS, PlayerInventory, TOTAL_INVENTORY_SLOTS},
    npc::NpcAiStyle,
    npc_dialogue::{PrefixCategory, npc_greeting, prefix_stats, reforge_cost_copper},
    recipes::CraftingEnvironment,
    session::GameSession,
    town::{TownBiome, calculate_happiness},
};
use tr_ui::{
    ButtonAction, ButtonConfig, ControlLayout, MapMode, StickConfig,
    achievements_ui::AchievementsUiState,
    bestiary_ui::BestiaryUiState,
    hud::InfoAccessoryRow,
    inventory::CRAFTING_VISIBLE_RECIPES,
    journey_ui::{
        DuplicationCategory, DuplicationEntry, JourneyPowersUiState, JourneyUiCommand,
        ResearchSlotState, TimeRate,
    },
    map::{MapCellSample, MapDiscoveryGrid, render_minimap_rgba},
    menus::{
        AppScreen, CHARACTER_NAME_MAX, CharacterColor, CharacterCreateState, ChatBoxState,
        ChatLine, ChestPanelState, CursorStack, DeathOverlayState, EquipmentPanelState,
        EquipmentTab, MenuAction, MenuController, MenuInput, MultiplayerMode, NpcActionButton,
        NpcDialogPanelState, SaveTarget, ShopItem, WORLD_NAME_MAX, WORLD_SEED_MAX, WorkshopTab,
        WorldCreateState, left_click_slot, right_click_slot,
    },
    settings::Settings,
    tooltip::{DamageClass, TooltipCard, TooltipItemInfo, build_item_tooltip},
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputTarget {
    CharacterName,
    WorldName,
    WorldSeed,
    MultiplayerHost,
    MultiplayerPort,
    MultiplayerPassword,
    MaxPlayers,
    BestiarySearch,
    JourneySearch,
    Chat,
    CharacterRename,
    WorldRename,
    ChestName,
}

/// Operations delegated to the platform shell.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayRequest {
    NewSmallWorld,
    SaveAndQuit,
    Quit,
    LoadCharacterAndWorld {
        player_path: Option<PathBuf>,
        world_path: PathBuf,
    },
    CreateCharacter(CharacterCreateState),
    CreateWorld(WorldCreateState),
    DeleteCharacter(PathBuf),
    DeleteWorld(PathBuf),
    ToggleFavorite(PathBuf),
    Rename {
        save: SaveTarget,
        name: String,
    },
    CheckContent(PathBuf),
    ConnectMultiplayer {
        host: String,
        port: u16,
        password: String,
    },
    SendChat(String),
    ToggleMod(usize),
    MoveModPriority {
        index: usize,
        delta: i32,
    },
    ReloadMods,
    ApplyAudioVolumes {
        master: f32,
        music: f32,
        sfx: f32,
    },
}

pub struct PlayUi {
    discovery: MapDiscoveryGrid,
    center: Option<IVec2>,
    map: RgbaImage,
    entries: Vec<CraftingEntryView>,
    cursor: Option<ItemStack>,
    selected: usize,
    pub achievements: AchievementsUiState,
    pub bestiary: BestiaryUiState,
    pub journey: JourneyPowersUiState,
    pub equipment: EquipmentPanelState,
    pub chat: ChatBoxState,
    pub death: DeathOverlayState,
    pub settings: Settings,
    pub hovered_tooltip: Option<TooltipCard>,
    pub active_text_field: Option<TextInputTarget>,
    pub menu: MenuController,
    pub(crate) workshop: WorkshopView,
    loadouts: [PlayerInventory; 3],
    pub(crate) gear: [Option<ItemStack>; 5],
    pub(crate) gear_dyes: [Option<ItemStack>; 5],
    vanity: Vec<Option<ItemStack>>,
    housing: Vec<(u16, &'static str, bool)>,
    pins: Vec<MapPinView<'static>>,
    buffs: Vec<(u16, u32)>,
    info: Vec<InfoAccessoryRow>,
    item_name: String,
    bosses: Vec<tr_sim::session::BossBarSnapshot>,
    guide_sample: Option<ItemStack>,
    guide_entries: Vec<CraftingEntryView>,
    guide_scroll: usize,
    reforge_cost: u64,
    previous_tick: u64,
    animation: u64,
    rename: Option<(SaveTarget, String)>,
    copied_seed: Option<String>,
    world_name: String,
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
            achievements: AchievementsUiState::new(),
            bestiary: BestiaryUiState::new_with_vanilla_core(),
            journey: {
                let mut ui = JourneyPowersUiState::new();
                ui.set_enabled_in_world(session.difficulty == DifficultyMode::Journey);
                ui
            },
            equipment: EquipmentPanelState::default(),
            chat: ChatBoxState::default(),
            death: DeathOverlayState::default(),
            settings: Settings::default(),
            hovered_tooltip: None,
            active_text_field: None,
            loadouts: std::array::from_fn(|_| PlayerInventory::new()),
            gear: [None; 5],
            gear_dyes: [None; 5],
            vanity: Vec::new(),
            housing: Vec::new(),
            pins: Vec::new(),
            buffs: Vec::new(),
            info: Vec::new(),
            item_name: String::new(),
            bosses: Vec::new(),
            guide_sample: None,
            guide_entries: Vec::new(),
            guide_scroll: 0,
            reforge_cost: 0,
            previous_tick: session.tick,
            animation: 0,
            rename: None,
            copied_seed: None,
            workshop: WorkshopView::default(),
            menu: MenuController {
                screen: AppScreen::InGame,
                home: AppScreen::MainMenu,
                ..Default::default()
            },
            world_name: String::new(),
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
        if driver.paused && self.screen() == AppScreen::InGame {
            self.set_screen(AppScreen::Pause);
        }
        driver.paused = self.screen() != AppScreen::InGame;
        self.animation = self.animation.wrapping_add(1);
        self.menu.advance_credits(1);
        self.settings.clone_from(&driver.ui.settings);
        self.apply_journey(driver);
        self.sync_overlay(driver);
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
                .map(|recipe_index| recipe_view(session, recipe_index, true))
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
            pointer,
            cursor: self.cursor,
            bag,
            scroll: offset,
            selected: self.selected,
        };
        let changed = self.last.as_ref() != Some(&state);
        if map.is_some() && self.last.as_ref().and_then(|old| old.map) != map {
            self.map = draw_map(session, mode, tile, &self.discovery);
        }
        self.last = Some(state);
        let tooltip = if self.screen() == AppScreen::InGame && !self.modal() && !self.death.active {
            self.tooltip_at(driver, pointer)
        } else {
            None
        };
        let dirty = tooltip != self.hovered_tooltip;
        self.hovered_tooltip = tooltip;
        changed
            || dirty
            || self.screen() != AppScreen::InGame
            || self.modal()
            || driver.ui.inventory.open
            || self.chat.open
            || self.death.active
            || self.animation % 6 == 0
    }

    pub fn scene<'a>(&'a self, driver: &'a GameDriver) -> FullUiScene<'a> {
        let state = self.last.as_ref().expect("update play UI before drawing");
        let inventory = &driver.ui.inventory;
        if self.screen() != AppScreen::InGame {
            return FullUiScene::default();
        }
        let s = &driver.session;
        let inv = &s.player.inventory;
        let v = s.player.vitals;
        let guide = self.npc.active_action == Some(NpcActionButton::Crafting);
        let reforge = self.npc.active_action == Some(NpcActionButton::Reforge);
        let mut ui = FullUiScene {
            hud: Some(HudOverlayView {
                life: v.life.max(0) as u32,
                max_life: v.max_life.max(0) as u32,
                mana: v.mana.max(0) as u32,
                max_mana: v.max_mana.max(0) as u32,
                life_fruit: s.upgrades.life_fruits.min(20) as u8,
                resource_style: self.settings.resource_bar_style,
                selected_item_name: &self.item_name,
                buffs: &self.buffs,
                boss_bar: self.bosses.first().map(|b| BossBarView {
                    name: b.name,
                    head_id: b.boss_head_id,
                    health: b.life.max(0) as u32,
                    max_health: b.max_life.max(0) as u32,
                }),
                event_bar: s.active_event_bar().map(|e| EventBarView {
                    title: e.name,
                    progress: e.progress,
                    wave: (e.wave != 0).then_some(e.wave),
                    points: Some(e.points),
                }),
                info_rows: &self.info,
                hotbar_locked: driver.ui.hud.extras.hotbar_locked,
            }),
            equipment: inventory.open.then_some(EquipmentPanelView {
                tab: self.equipment.tab,
                loadout_index: self.equipment.loadout_index,
                defense: self.equipment.defense,
                armor: &inv.armor,
                accessories: &inv.accessories,
                vanity: &self.vanity,
                dye: if self.equipment.tab == EquipmentTab::Equipment {
                    &self.gear_dyes
                } else {
                    &inv.dye
                },
                accessory_visible: &self.equipment.accessory_visible,
                equipment: &self.gear,
                housing_npcs: &self.housing,
                housing_query_mode: self.equipment.housing_query_mode,
            }),
            chat: Some(ChatBoxView {
                lines: &self.chat.messages,
                open: self.chat.open,
                input: &self.chat.input,
            }),
            death: self.death.active.then_some(DeathOverlayView {
                message: &self.death.message,
                coins_dropped_copper: self.death.coins_dropped_copper,
                respawn_seconds: self.death.respawn_seconds,
            }),
            tooltip: self.hovered_tooltip.as_ref(),
            reforge: (self.npc.active && reforge).then(|| ReforgePanelView {
                item: self.reforge.map(|(_, item, _)| item),
                cost_copper: self.reforge_cost,
                prefix_preview: &self.npc.dialogue,
            }),
            guide_craft: (self.npc.active && guide).then_some(GuideCraftView {
                sample_item: self.guide_sample,
                recipes: &self.guide_entries,
                scroll_offset: self.guide_scroll,
            }),
            map_pins: &self.pins,
            quick_buttons: inventory.open.then_some(QuickButtonsView {
                journey: s.difficulty == DifficultyMode::Journey,
                trash: inv.trash_slot,
            }),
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
        if self.screen() != AppScreen::InGame || self.modal() {
            let hit = hit_test_screen(
                driver.viewport.width,
                driver.viewport.height,
                &self.context(pos),
                pos,
            );
            if self.rename.is_some() {
                self.finish_edit(driver, false);
                return true;
            }
            self.finish_edit(driver, false);
            if let Some(hit) = hit {
                self.screen_hit(driver, hit, right);
            }
            return true;
        }
        if self.chat.open || self.chest.rename_mode {
            self.finish_edit(driver, false);
            return true;
        }
        if driver.session.is_player_dead() {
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
            self.map_click(driver, pos);
            return true;
        }
        if self.panel_click(driver, pos, right) {
            return true;
        }
        let view = self.scene(driver);
        if let Some(index) = hit_test_chest_slot(w, h, &view, pos) {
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
        self.set_world_name(world_name);
        self.menu.set_content_available(true);
        self.set_screen(AppScreen::MainMenu);
        driver.paused = true;
    }
    pub fn set_world_name(&mut self, name: &str) {
        self.world_name = name.to_owned();
    }
    pub fn set_touch_override(&mut self, value: Option<bool>) {
        self.touch_override = value;
    }
    pub fn set_screen(&mut self, screen: AppScreen) {
        self.menu.screen = screen;
        self.menu.selection = 0;
        self.menu.pending_delete = None;
        self.menu.last_error = None;
        self.active_text_field = None;
        self.bestiary.open = false;
        self.journey.close();
        self.achievements.open = screen == AppScreen::Achievements;
        self.chat.open = false;
    }
    pub fn selected_player_path(&self) -> Option<PathBuf> {
        self.menu
            .selected_character
            .and_then(|i| self.menu.characters.get(i))
            .map(|s| PathBuf::from(&s.path_hint))
    }
    pub fn sync_mods(&mut self, mods: &ActiveModHost) {
        mods.sync_workshop_ui(&mut self.menu.workshop);
        self.menu.workshop.tab = WorkshopTab::ModPacks;
        if self.screen() == AppScreen::Workshop {
            self.menu.selection = self.menu.selection.min(self.menu.option_count() - 1);
        }
        let report = mods.report();
        self.workshop = WorkshopView {
            wasm_active: report.wasm_active,
            error: report.errors.into_iter().next(),
            status: String::new(),
            rows: mods
                .manager
                .mods
                .iter()
                .map(|entry| {
                    let manifest = &entry.package.manifest;
                    ModRow {
                        author: format!("by {}", manifest.author),
                        description: manifest.description.clone(),
                        contents: format!(
                            "{}+{} Items   +{} Recipes   +{} NPCs",
                            if entry.package.wasm_bytes.is_some() {
                                "[Wasm]   "
                            } else {
                                ""
                            },
                            manifest.items.len(),
                            manifest.recipes.len(),
                            manifest.npcs.len()
                        ),
                    }
                })
                .collect(),
        };
        self.last = None;
    }

    pub fn sync_saves(&mut self, mgr: &SaveManager) {
        let selected = self.selected_player_path();
        match (mgr.list_character_summaries(), mgr.list_world_summaries()) {
            (Ok(players), Ok(worlds)) => {
                self.menu.characters = players;
                self.menu.worlds = worlds;
                self.menu.selected_character = selected.and_then(|p| {
                    self.menu
                        .characters
                        .iter()
                        .position(|s| Path::new(&s.path_hint) == p)
                });
                self.menu.selected_world = None;
                self.menu.selection = self
                    .menu
                    .selection
                    .min(self.menu.option_count().saturating_sub(1));
            }
            (Err(e), _) | (_, Err(e)) => self.menu.last_error = Some(e.to_string()),
        }
    }
    pub fn modal(&self) -> bool {
        self.bestiary.open || self.journey.open || self.achievements.open
    }
    fn context(&self, pointer: Vec2) -> ScreenRenderContext<'_> {
        ScreenRenderContext {
            menu: &self.menu,
            settings: &self.settings,
            achievements: &self.achievements,
            bestiary: &self.bestiary,
            journey: &self.journey,
            pointer,
            tick: self.animation,
        }
    }
    pub fn push_chat(&mut self, text: impl Into<String>, color: Color) {
        self.chat.push(ChatLine {
            text: text.into(),
            color,
            ttl_ticks: 600,
        });
    }
    pub fn open_chat(&mut self) {
        self.chat.open = true;
        self.active_text_field = Some(TextInputTarget::Chat);
    }
    pub fn handle_text_input(&mut self, ch: char) {
        if !ch.is_control() {
            self.edit_text(Some(ch));
        }
    }
    pub fn handle_backspace(&mut self) {
        self.edit_text(None);
    }
    fn edit_text(&mut self, ch: Option<char>) {
        use TextInputTarget::*;
        let Some(field) = self.active_text_field else {
            return;
        };
        let m = &mut self.menu;
        let (text, max) = match field {
            CharacterName => (&mut m.character_create.name, CHARACTER_NAME_MAX),
            WorldName => (&mut m.world_create.name, WORLD_NAME_MAX),
            WorldSeed => (&mut m.world_create.seed, WORLD_SEED_MAX),
            MultiplayerHost => (&mut m.multiplayer.host, 255),
            MultiplayerPassword => (&mut m.multiplayer.password, 128),
            MultiplayerPort | MaxPlayers => {
                let number = if field == MultiplayerPort {
                    m.multiplayer.port
                } else {
                    m.multiplayer.max_players.into()
                };
                let value = match ch {
                    None => number / 10,
                    Some(c) => {
                        let Some(v) = c
                            .to_digit(10)
                            .and_then(|n| u16::try_from(u32::from(number) * 10 + n).ok())
                        else {
                            return;
                        };
                        v
                    }
                };
                if field == MultiplayerPort {
                    m.multiplayer.port = value;
                } else if let Ok(n) = u8::try_from(value) {
                    m.multiplayer.max_players = n;
                }
                return;
            }
            Chat => (&mut self.chat.input, 256),
            ChestName => (&mut self.chest.name, 20),
            CharacterRename => (&mut m.characters[m.selection].name, CHARACTER_NAME_MAX),
            WorldRename => (&mut m.worlds[m.selection].name, WORLD_NAME_MAX),
            BestiarySearch => {
                self.bestiary.scroll_row = 0;
                (&mut self.bestiary.search_query, 64)
            }
            JourneySearch => {
                self.journey.scroll_row = 0;
                (&mut self.journey.search_query, 64)
            }
        };
        if let Some(c) = ch {
            if text.chars().count() < max {
                text.push(c);
            }
        } else {
            text.pop();
        }
    }
    fn finish_edit(&mut self, driver: &mut GameDriver, submit: bool) {
        match self.active_text_field.take() {
            Some(TextInputTarget::Chat) => {
                if submit && let Some(input) = self.chat.submit() {
                    let text = input
                        .trim()
                        .strip_prefix("/say ")
                        .unwrap_or(input.trim())
                        .trim();
                    if !text.is_empty() {
                        if driver.live_client.is_some() || text.starts_with('/') {
                            self.request = Some(PlayRequest::SendChat(text.into()));
                        } else {
                            self.push_chat(text, Color::WHITE);
                        }
                    }
                }
                self.chat.input.clear();
                self.chat.open = false;
            }
            Some(TextInputTarget::ChestName) => {
                if let Some(chest) = self
                    .chest
                    .open_chest
                    .and_then(|i| driver.session.chests.get_mut(i))
                {
                    if submit {
                        chest.name = self.chest.name.clone();
                    } else {
                        self.chest.name = chest.name.clone();
                    }
                }
                self.chest.rename_mode = false;
            }
            Some(TextInputTarget::CharacterRename | TextInputTarget::WorldRename) => {
                if let Some((target, original)) = self.rename.take() {
                    let i = self.menu.selection;
                    let name = match target {
                        SaveTarget::Character(_) => &mut self.menu.characters[i].name,
                        SaveTarget::World(_) => &mut self.menu.worlds[i].name,
                    };
                    let edited = std::mem::replace(name, original);
                    if submit && let Some(action) = self.menu.rename_selected(&edited) {
                        self.action(action);
                    }
                }
            }
            _ => {}
        }
    }
    fn action(&mut self, action: MenuAction) {
        use MenuAction::*;
        let req = match action {
            StartSingleplayer { .. } => {
                let Some(world) = self
                    .menu
                    .selected_world
                    .and_then(|i| self.menu.worlds.get(i))
                else {
                    return;
                };
                let world_path = PathBuf::from(&world.path_hint);
                self.menu.screen = AppScreen::WorldSelect;
                PlayRequest::LoadCharacterAndWorld {
                    player_path: self.selected_player_path(),
                    world_path,
                }
            }
            CreatePlayer(c) => {
                // MenuController adds a provisional row. Only files written by SaveManager may become playable.
                self.menu.characters.pop();
                self.menu.selected_character = None;
                self.set_screen(AppScreen::CharacterCreate);
                PlayRequest::CreateCharacter(c)
            }
            CreateWorld(w) => PlayRequest::CreateWorld(w),
            Delete(SaveTarget::Character(p)) => PlayRequest::DeleteCharacter(p.into()),
            Delete(SaveTarget::World(p)) => PlayRequest::DeleteWorld(p.into()),
            Rename { save, name } => PlayRequest::Rename { save, name },
            SetFavorite {
                save: SaveTarget::Character(p) | SaveTarget::World(p),
                ..
            } => PlayRequest::ToggleFavorite(p.into()),
            ConnectMultiplayer {
                host,
                port,
                password,
            } => PlayRequest::ConnectMultiplayer {
                host,
                port,
                password,
            },
            HostAndPlay { .. } => {
                self.menu.multiplayer.status_message =
                    "Hosting requires a separate server. Choose Join via IP to connect.".into();
                return;
            }
            PrepareContent(path) => PlayRequest::CheckContent(path),
            SaveAndExit => PlayRequest::SaveAndQuit,
            QuitApp => PlayRequest::Quit,
            ResumeGame | CopySeed(_) | SetCloud { .. } => return,
        };
        self.request = Some(req);
    }
    pub fn handle_menu_input(&mut self, driver: &mut GameDriver, input: MenuInput) {
        use MenuInput::*;
        if self.active_text_field.is_some() {
            if matches!(input, Confirm | Back) {
                self.finish_edit(driver, input == Confirm);
            }
            return;
        }
        if self.modal() && self.screen() == AppScreen::InGame {
            if input == Back {
                self.bestiary.open = false;
                self.journey.close();
                self.achievements.open = false;
            }
            return;
        }
        if input == Back && self.screen() == AppScreen::InGame {
            if matches!(driver.ui.map.mode, MapMode::Fullscreen | MapMode::Overlay) {
                driver.ui.map.set_mode(MapMode::Minimap);
                return;
            }
            if self.panel_open() || driver.ui.inventory.open {
                self.close_panel(driver);
                return;
            }
        }
        // MenuController toggles packs locally. Native mods must be persisted
        // and applied by the host for keyboard and pointer input alike.
        if self.screen() == AppScreen::Workshop
            && input == Confirm
            && self.menu.workshop.tab == WorkshopTab::ModPacks
            && let Some(index) = self.menu.selection.checked_sub(2)
        {
            self.request = Some(PlayRequest::ToggleMod(index));
            return;
        }
        let old = self.screen();
        if let Some(action) = self.menu.handle_input(input) {
            self.action(action);
        }
        if self.screen() != old {
            self.achievements.open = self.screen() == AppScreen::Achievements;
            if self.screen() == AppScreen::WorldCreate
                && let Some(seed) = self.copied_seed.take()
            {
                self.menu.world_create.seed = seed;
            }
        }
        driver.paused = self.screen() != AppScreen::InGame;
    }
    pub fn scroll(&mut self, delta: i32) -> bool {
        if self.bestiary.open {
            self.bestiary.scroll_by(delta);
        } else if self.journey.open {
            self.journey.scroll_duplication_rows(delta);
        } else if self.screen() == AppScreen::Achievements {
            self.achievements.scroll_by(delta);
        } else if self.screen() == AppScreen::Workshop {
            let visible = if self.menu.workshop.tab == WorkshopTab::ModPacks {
                MOD_ROWS
            } else {
                7
            };
            let count = self.menu.workshop.packs().len();
            if count > visible {
                self.menu.selection = self
                    .menu
                    .selection
                    .max(visible + 1)
                    .saturating_add_signed(delta as isize)
                    .clamp(visible + 1, count + 1);
            }
        } else if matches!(
            self.screen(),
            AppScreen::CharacterSelect | AppScreen::WorldSelect
        ) && self.active_text_field.is_none()
            && self.menu.pending_delete.is_none()
        {
            self.menu.selection = self
                .menu
                .selection
                .saturating_add_signed(delta as isize)
                .min(self.menu.option_count().saturating_sub(1));
        } else if self.npc.active && self.npc.active_action == Some(NpcActionButton::Crafting) {
            self.guide_scroll = self
                .guide_scroll
                .saturating_add_signed(delta as isize)
                .min(self.guide_entries.len().saturating_sub(9));
        } else {
            return false;
        }
        true
    }
    fn confirm_at(&mut self, driver: &mut GameDriver, i: usize) {
        self.menu.selection = i;
        self.handle_menu_input(driver, MenuInput::Confirm);
    }
    fn screen_hit(&mut self, driver: &mut GameDriver, hit: ScreenHit, right: bool) {
        use ScreenHit::*;
        let m = &mut self.menu;
        let c = &mut m.character_create;
        let w = &mut m.world_create;
        let j = &mut self.journey;
        match hit {
            MainMenuOption(opt) => {
                let i = tr_ui::menus::MainMenuOption::ALL
                    .iter()
                    .position(|&v| v == opt)
                    .unwrap();
                self.confirm_at(driver, i);
            }
            CharacterPlay(i) | WorldPlay(i) => self.confirm_at(driver, i),
            CharacterFavorite(i) | WorldFavorite(i) => {
                m.selection = i;
                if let Some(a) = m.toggle_favorite() {
                    self.action(a);
                }
            }
            CharacterCloud(_) => m.last_error = Some("Cloud storage unavailable".into()),
            CharacterRename(i) | WorldRename(i) => {
                m.selection = i;
                let (field, target, name) = if matches!(hit, CharacterRename(_)) {
                    let p = &m.characters[i];
                    (
                        TextInputTarget::CharacterRename,
                        SaveTarget::Character(p.path_hint.clone()),
                        p.name.clone(),
                    )
                } else {
                    let p = &m.worlds[i];
                    (
                        TextInputTarget::WorldRename,
                        SaveTarget::World(p.path_hint.clone()),
                        p.name.clone(),
                    )
                };
                self.active_text_field = Some(field);
                self.rename = Some((target, name));
            }
            CharacterDelete(i) | WorldDelete(i) => {
                m.selection = i;
                if m.pending_delete.is_some() {
                    self.handle_menu_input(driver, MenuInput::Confirm);
                } else {
                    m.request_delete();
                }
            }
            CharacterNew => {
                let i = m.characters.len();
                self.confirm_at(driver, i);
            }
            WorldNew => {
                let i = m.worlds.len();
                self.confirm_at(driver, i);
            }
            WorldCopySeed(i) => {
                self.copied_seed = Some(m.worlds[i].seed.clone());
                m.last_error = Some("Seed copied for next world".into());
            }
            Back => self.handle_menu_input(driver, MenuInput::Back),
            CharCreateDifficulty(d) => c.difficulty = d,
            CharCreateGender => c.toggle_gender(),
            CharCreateClothingDelta(d) => {
                c.set_clothing_style((i32::from(c.clothing_style) + d).rem_euclid(11) as u8)
            }
            CharCreateHairDelta(d) => {
                c.set_hair_style(((i32::from(c.hair_style) - 1 + d).rem_euclid(165) + 1) as u16)
            }
            CharCreateColorTarget(t) => {
                m.selection = CharacterColor::ALL.iter().position(|&v| v == t).unwrap()
            }
            CharCreateSlider { channel, value } => {
                let t = CharacterColor::ALL[m.selection % CharacterColor::ALL.len()];
                let mut color = c.color_picker(t);
                match channel {
                    0 => color.hue = value,
                    1 => color.saturation = value,
                    _ => color.lightness = value,
                }
                c.set_color(t, color);
            }
            CharCreateRandomize => {
                let mut seed = random_seed();
                c.randomize(|| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed
                });
            }
            CharCreateNameField => self.active_text_field = Some(TextInputTarget::CharacterName),
            WorldCreateSize(size) => w.set_size(size),
            WorldCreateDifficulty(d) => w.difficulty = d,
            WorldCreateEvil(e) => w.set_evil(e),
            WorldCreateSecretSeed(i) => {
                w.select_secret_seed(i);
            }
            WorldCreateRandomizeSeed => w.seed = random_seed().to_string(),
            WorldCreateNameField => self.active_text_field = Some(TextInputTarget::WorldName),
            WorldCreateSeedField => self.active_text_field = Some(TextInputTarget::WorldSeed),
            WorldCreateSubmit | CharCreateSubmit => self.confirm_at(driver, 0),
            MultiplayerTab(mode) => {
                m.multiplayer_mode = Some(mode);
                m.selection = usize::from(mode == MultiplayerMode::HostAndPlay);
            }
            MultiplayerConnect => {
                let i = usize::from(
                    m.screen == AppScreen::MultiplayerMenu
                        && m.multiplayer_mode == Some(MultiplayerMode::HostAndPlay),
                );
                self.confirm_at(driver, i);
            }
            MultiplayerField(k) => {
                self.active_text_field = Some(match k {
                    0 => TextInputTarget::MultiplayerHost,
                    1 => TextInputTarget::MultiplayerPort,
                    2 => TextInputTarget::MultiplayerPassword,
                    _ => TextInputTarget::MaxPlayers,
                })
            }
            SettingsTab(tab) => m.settings_tab = tab,
            SettingsSlider { row, value } => self.change_setting(driver, row, value),
            SettingsRow(i) => self.change_setting(driver, i, 0.),
            SettingsSaveAndExit => {
                self.set_screen(AppScreen::Pause);
                self.confirm_at(driver, 1);
            }
            AchievementCategory(cat) => {
                self.achievements.category_filter = cat;
                self.achievements.scroll_offset = 0;
            }
            AchievementRow(i) => {
                self.achievements.selected_id =
                    self.achievements.filtered_defs().get(i).map(|a| a.id)
            }
            BestiarySearch => self.active_text_field = Some(TextInputTarget::BestiarySearch),
            BestiaryFilter(f) => self.bestiary.toggle_filter(f),
            BestiarySort(s) => self.bestiary.set_sort(s),
            BestiaryCard(i) => self.bestiary.select_visible_slot(i),
            BestiaryClose => self.bestiary.open = false,
            JourneyTab(tab) => j.set_tab(tab),
            JourneyResearchSacrifice => j.request_sacrifice(),
            JourneySearch => self.active_text_field = Some(TextInputTarget::JourneySearch),
            JourneyCategory(cat) => j.set_dup_category(cat),
            JourneyDuplicateItem(id) => j.click_duplicate_item(id, !right),
            JourneyTimeFreeze => j.toggle_time_frozen(),
            JourneyTimePreset(p) => j.set_time_preset(p),
            JourneyTimeRate(r) => j.set_time_rate(r),
            JourneyToggle(k) => match k {
                0 => j.toggle_godmode(),
                1 => j.toggle_placement_range_boost(),
                2 => j.toggle_infection_spread_disabled(),
                3 => j.toggle_wind_frozen(),
                _ => j.toggle_rain_frozen(),
            },
            JourneySlider { kind, value } => match kind {
                0 => j.set_wind_speed(2. * value - 1.),
                1 => j.set_rain_intensity(value),
                2 => j.set_spawn_rate(value * 10.),
                _ => j.set_difficulty_slider(0.5 + 2.5 * value),
            },
            JourneyClose => j.close(),
            WorkshopTab(t) => {
                m.workshop.tab = t;
                m.selection = usize::from(t == tr_ui::menus::WorkshopTab::ModPacks);
            }
            WorkshopTogglePack(i) => {
                if m.workshop.tab == tr_ui::menus::WorkshopTab::ModPacks {
                    self.request = Some(PlayRequest::ToggleMod(i));
                } else {
                    m.workshop.toggle(i);
                }
            }
            WorkshopMovePack { index, delta } => {
                self.request = Some(PlayRequest::MoveModPriority { index, delta });
            }
            WorkshopReload => self.request = Some(PlayRequest::ReloadMods),
            ContentOnboardingContinue => self.handle_menu_input(driver, MenuInput::Confirm),
        }
        self.apply_journey(driver);
    }
    fn change_setting(&mut self, driver: &mut GameDriver, row: usize, v: f32) {
        use tr_ui::settings::{SettingsTab::*, *};
        let s = &mut self.settings;
        match (self.menu.settings_tab, row) {
            (General, 0) => s.autosave ^= true,
            (General, 1) => s.autopause ^= true,
            (General, 2) => {
                s.map_enabled ^= true;
                if !s.map_enabled {
                    driver.ui.map.set_mode(MapMode::Hidden);
                }
            }
            (General, 3) => s.placement_preview ^= true,
            (General, 4) => s.smart_cursor_toggle ^= true,
            (General, 5) => s.set_language(if s.language == "en-US" {
                "es-ES"
            } else {
                "en-US"
            }),
            (Interface, 0) => s.set_ui_scale(MIN_UI_SCALE + v * (MAX_UI_SCALE - MIN_UI_SCALE)),
            (Interface, 1) => s.set_parallax_percent((v * 100.).round() as u8),
            (Interface, 2) => {
                s.cycle_resource_bar_style();
            }
            (Interface, 3) => s.set_touch_opacity(v),
            (Video, 0) => s.graphics.fullscreen ^= true,
            (Video, 1) => {
                (s.graphics.width, s.graphics.height) = match s.graphics.width {
                    1280 => (1600, 900),
                    1600 => (1920, 1080),
                    _ => (1280, 720),
                };
            }
            (Video, 2) => s.graphics.vsync ^= true,
            (Video, 3) => s.frame_skip ^= true,
            (Video, 4) => s.backgrounds_enabled ^= true,
            (Video, 5) => {
                s.cycle_lighting_mode();
            }
            (Video, 6) => {
                s.graphics.frame_rate_limit = MIN_FRAME_RATE_LIMIT
                    + (v * (MAX_FRAME_RATE_LIMIT - MIN_FRAME_RATE_LIMIT) as f32).round() as u32
            }
            (Video, 7) => {
                s.graphics.render_scale =
                    MIN_RENDER_SCALE + v * (MAX_RENDER_SCALE - MIN_RENDER_SCALE)
            }
            (Volume, _) => {
                let a = &mut s.audio;
                match row {
                    0 => a.set_master_volume(v),
                    1 => a.set_music_volume(v),
                    2 => a.set_sound_volume(v),
                    3 => a.set_ambient_volume(v),
                    _ => a.muted ^= true,
                }
                self.request = Some(PlayRequest::ApplyAudioVolumes {
                    master: if a.muted { 0. } else { a.master_volume },
                    music: a.music_volume,
                    sfx: a.sound_volume,
                });
            }
            (Cursor, _) => {
                let c = if row < 3 {
                    &mut s.cursor_color
                } else {
                    &mut s.cursor_border_color
                };
                let value = (v * 255.).round() as u8;
                match row % 3 {
                    0 => c.r = value,
                    1 => c.g = value,
                    _ => c.b = value,
                }
            }
            (Controls, 0) => {
                s.set_input_mode(match s.input_mode {
                    InputMode::Auto => InputMode::Touch,
                    InputMode::Touch => InputMode::KeyboardMouse,
                    InputMode::KeyboardMouse => InputMode::Auto,
                });
                self.touch_override = match s.input_mode {
                    InputMode::Touch => Some(true),
                    InputMode::KeyboardMouse => Some(false),
                    InputMode::Auto => None,
                };
            }
            (Controls, 1) => {
                s.controls.mouse_sensitivity =
                    MIN_MOUSE_SENSITIVITY + v * (MAX_MOUSE_SENSITIVITY - MIN_MOUSE_SENSITIVITY)
            }
            (Controls, 2) => s.controls.deadzone = v * MAX_CONTROL_DEADZONE,
            (Controls, 3) => s.controls.auto_fire ^= true,
            (Controls, 4) => s.controls.aim_assist ^= true,
            (Controls, 5) => s.controls.haptic_feedback ^= true,
            _ => {}
        }
        driver.ui.settings = s.clone();
    }
}

fn random_seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u32
}

fn npc_name(id: u16) -> &'static str {
    match id {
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
    }
}
fn recipe_view(s: &GameSession, recipe_index: usize, can_craft: bool) -> CraftingEntryView {
    let recipe = &s.recipes.recipes()[recipe_index];
    CraftingEntryView {
        recipe_index,
        output_item: recipe.output_item.get(),
        output_stack: recipe.output_count,
        ingredients: recipe
            .ingredients
            .iter()
            .map(|i| (i.item_id.get(), i.count))
            .collect(),
        can_craft,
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
            let name = npc_name(id.get());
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
        self.guide_sample = None;
        self.guide_entries.clear();
        self.guide_scroll = 0;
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
}

impl PlayUi {
    pub fn render(
        &self,
        image: &mut RgbaImage,
        cache: &mut TextureCache,
        driver: &GameDriver,
    ) -> std::io::Result<()> {
        if self.screen() == AppScreen::InGame {
            render_full_ui(image, cache, &self.scene(driver))?;
        }
        if self.screen() != AppScreen::InGame || self.modal() {
            render_screen_with_mods(
                image,
                cache,
                &self.context(self.last.as_ref().map_or(Vec2::ZERO, |s| s.pointer)),
                Some(&self.workshop),
            );
        }
        Ok(())
    }

    fn panel_action(&mut self, driver: &mut GameDriver, action: PanelAction) {
        use PanelAction::*;
        let session = &mut driver.session;
        match action {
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
                self.npc.press_button(NpcActionButton::Crafting);
                self.offers.clear();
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
            self.guide_sample = Some(item);
            self.guide_scroll = 0;
            self.guide_entries = recipes
                .iter()
                .map(|&recipe_index| recipe_view(session, recipe_index, false))
                .collect();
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
                self.reforge_cost = cost.into();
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

fn item_label(id: ItemId) -> String {
    format!("Item #{}", id.get())
}

// The simulation owns the sacrifice itself. Estimate the first progress bar from
// its public categories, then prefer the recorded requirement on later visits.
fn category(s: &GameSession, item: ItemStack) -> ResearchCategory {
    use ResearchCategory::*;
    let id = item.item_id;
    if s.loot_db.boss_by_bag(id).is_some() {
        return BossBag;
    }
    if item.is_coin() {
        return Coin;
    }
    if item.is_ammo() {
        return Ammo;
    }
    match id.get() {
        19..=22 | 57 | 117 | 175 | 381..=382 | 391 | 704..=707 => return Bar,
        28 | 110 | 188..=190 | 499 | 500 => return Potion,
        _ => {}
    }
    if let Some(d) = s.catalog().and_then(|c| c.item(id)) {
        if d.accessory {
            return Accessory;
        }
        if d.defense > 0 {
            return Armor;
        }
        if d.ammo > 0 {
            return Ammo;
        }
        if d.pick > 0 || d.axe > 0 || d.hammer > 0 {
            return Tool;
        }
        if d.damage > 0 && !d.consumable {
            return Weapon;
        }
        if d.heal_life > 0 || d.heal_mana > 0 {
            return Potion;
        }
        if d.buff_type.is_some() && d.consumable {
            return BuffPotion;
        }
        if d.create_wall.is_some() {
            return Wall;
        }
        if d.create_tile.is_some() {
            return Block;
        }
    }
    if item.max_stack == 1 { Weapon } else { Other }
}
fn sort_slots(slots: &mut [Option<ItemStack>]) {
    let mut items: Vec<_> = slots
        .iter_mut()
        .filter(|s| !s.is_some_and(|i| i.favorited))
        .filter_map(Option::take)
        .collect();
    items.sort_by_key(|i| (i.item_id.get(), std::cmp::Reverse(i.stack)));
    for (dest, item) in slots.iter_mut().filter(|s| s.is_none()).zip(items) {
        *dest = Some(item);
    }
}
impl PlayUi {
    fn sync_journey(&mut self, s: &GameSession) {
        let j = &mut self.journey;
        j.set_enabled_in_world(s.difficulty == DifficultyMode::Journey);
        if !j.enabled_in_world {
            return;
        }
        let research = &s.progression.journey.research;
        let powers = s.progression.journey.powers;
        j.time_frozen = powers.time_frozen;
        j.time_rate = TimeRate::ALL
            .into_iter()
            .find(|r| r.multiplier() == powers.time_speed_mult)
            .unwrap_or_default();
        j.godmode = powers.godmode;
        j.infection_spread_disabled = powers.infection_spread_disabled;
        j.spawn_rate = powers.spawn_rate_mult;
        j.placement_range_boost = powers.increased_placement_range;
        j.difficulty_slider = powers.difficulty_slider;
        if !j.wind_frozen {
            j.wind_speed = s.events.weather.wind_speed_current;
        }
        if !j.rain_frozen {
            j.rain_intensity = s.events.weather.max_rain;
        }
        if let Some(&stack) = s.player.inventory.selected_item() {
            let id = stack.item_id;
            j.set_research_slot(ResearchSlotState {
                item_id: Some(id.get()),
                item_name: item_label(id),
                stack_in_slot: stack.stack,
                sacrificed_so_far: research.sacrificed(id),
                required_total: research
                    .entry(id)
                    .map_or_else(|| category(s, stack).requirement(), |e| e.required),
            });
        } else {
            j.clear_research_slot();
        }
        if research.unlocked_count() != j.unlocked_items.len() {
            j.unlocked_items.clear();
            for raw in 1..tr_core::ITEM_COUNT as u16 {
                let Ok(id) = ItemId::new(raw) else { continue };
                if !research.can_duplicate(id) {
                    continue;
                }
                let max = s
                    .catalog()
                    .and_then(|c| c.item(id))
                    .map_or(1, |d| d.max_stack.max(1));
                use ResearchCategory::*;
                let cat = match category(s, ItemStack::new(id, 1, max)) {
                    Weapon | Tool => DuplicationCategory::Weapons,
                    Armor => DuplicationCategory::Armor,
                    Accessory => DuplicationCategory::Accessories,
                    Potion | BuffPotion | Ammo => DuplicationCategory::Consumables,
                    Block | Wall => DuplicationCategory::Blocks,
                    Bar | Ore => DuplicationCategory::Materials,
                    _ => DuplicationCategory::Misc,
                };
                j.unlocked_items
                    .push(DuplicationEntry::new(raw, item_label(id), max, cat));
            }
        }
    }
    fn apply_journey(&mut self, driver: &mut GameDriver) {
        use JourneyUiCommand::*;
        let s = &mut driver.session;
        let commands = self.journey.take_commands();
        if s.difficulty != DifficultyMode::Journey {
            return;
        }
        let changed = !commands.is_empty();
        let mut weather = false;
        for command in commands {
            let p = &mut s.progression.journey.powers;
            match command {
                SacrificeSlot => {
                    if s.player.inventory.selected_item().map(|i| i.item_id.get())
                        != self.journey.research_slot.item_id
                    {
                        continue;
                    }
                    if let Err(e) = s.journey_research_item(s.player.inventory.selected_hotbar) {
                        self.push_chat(e, Color::WHITE);
                    }
                }
                DuplicateItem { item_id, stack } => {
                    if let Err(e) = s.journey_duplicate_item(item_id, stack) {
                        self.push_chat(e, Color::WHITE);
                    }
                }
                SetTimePreset(t) => {
                    let _ = s.journey_set_time(t.is_day(), t.ticks().into());
                }
                SetTimeRate(rate) => p.set_time_speed_mult(rate.multiplier()),
                SetTimeFrozen(b) => p.time_frozen = b,
                SetSpawnRate(x) => p.set_spawn_rate_mult(x),
                SetDifficultySlider(x) => p.set_difficulty_slider(x),
                SetGodmode(b) => p.godmode = b,
                SetPlacementRangeBoost(b) => p.increased_placement_range = b,
                SetInfectionSpreadDisabled(b) => p.infection_spread_disabled = b,
                SetWindSpeed(_) | SetRainIntensity(_) => weather = true,
                SetWindFrozen(_) | SetRainFrozen(_) => {}
            }
        }
        let j = &self.journey;
        if weather || j.rain_frozen || j.wind_frozen {
            let current = s.events.weather;
            let wind = if weather || j.wind_frozen {
                j.wind_speed
            } else {
                current.wind_speed_current
            };
            let (ticks, intensity) = if weather || j.rain_frozen {
                (
                    if j.rain_intensity > 0. {
                        current.rain_time.max(3600)
                    } else {
                        0
                    },
                    j.rain_intensity,
                )
            } else {
                (current.rain_time, current.max_rain)
            };
            let _ = s.journey_set_weather(ticks, intensity, wind);
        }
        if changed {
            self.sync_journey(s);
            driver.sync_hud();
        }
    }
    fn sync_overlay(&mut self, driver: &GameDriver) {
        let s = &driver.session;
        let inv = &s.player.inventory;
        self.chat.advance(
            s.tick
                .saturating_sub(self.previous_tick)
                .min(u32::MAX.into()) as u32,
        );
        self.previous_tick = s.tick;
        if s.is_player_dead() {
            let msg = s.last_death_message().unwrap_or("You died");
            if !self.death.active {
                self.push_chat(msg, Color::rgb(255, 128, 128));
            }
            self.death.show(
                msg,
                s.dropped_coins_copper(),
                s.respawn_ticks_remaining().div_ceil(60).min(255) as u8,
            );
        } else {
            self.death.dismiss();
        }
        let bosses = s.active_boss_bars();
        for b in &bosses {
            if !self.bosses.iter().any(|old| old.name == b.name) {
                self.push_chat(format!("{} has awoken!", b.name), Color::rgb(204, 128, 255));
            }
        }
        self.bosses = bosses;
        for card in &mut self.bestiary.entries {
            if let Ok(id) = NpcId::new(card.npc_id) {
                card.kills = s.progression.bestiary.kills(id);
            }
        }
        self.sync_journey(s);
        self.item_name = inv
            .selected_item()
            .map(|i| item_label(i.item_id))
            .unwrap_or_default();
        self.buffs.clear();
        self.buffs.extend(
            s.player
                .buffs
                .iter()
                .map(|b| (b.id.get(), b.remaining_ticks)),
        );
        let r = s.info_readout();
        self.info.clear();
        for (icon_id, label, value) in [
            (0, "Time", r.time_text),
            (1, r.layer_name, format!("{} ft", r.depth_feet)),
            (2, "Compass", format!("{} ft", r.compass_feet)),
            (3, "Enemies", r.nearby_enemies.to_string()),
            (4, "DPS", r.dps.to_string()),
            (5, "Speed", format!("{} mph", r.speed_mph)),
            (
                6,
                if r.raining { "Rain" } else { "Wind" },
                format!("{} mph", r.wind_mph),
            ),
            (7, "Moon", r.moon_phase.to_string()),
            (8, "Fishing", r.fishing_power.to_string()),
        ] {
            self.info.push(InfoAccessoryRow {
                icon_id,
                label: label.into(),
                value,
            });
        }
        if let Some(id) = r.rarest_creature {
            self.info.push(InfoAccessoryRow {
                icon_id: 9,
                label: "Rare NPC".into(),
                value: id.to_string(),
            });
        }
        self.equipment.defense = s.equip_stats.defense;
        self.vanity.clear();
        self.vanity.extend(inv.vanity_armor);
        self.vanity.extend(inv.vanity_accessories);
        self.housing.clear();
        self.pins.clear();
        let center = world_to_tile(player_center(s));
        let mut pin = |kind, label, tile: IVec2| {
            let position = map_position(center, tile);
            if (0.0..=1.0).contains(&position.x) && (0.0..=1.0).contains(&position.y) {
                self.pins.push(MapPinView {
                    kind,
                    label,
                    position,
                });
            }
        };
        pin(MapPinKind::Spawn, "Spawn", s.player.spawn);
        if let Some(tile) = s.furniture.bed.spawn_point {
            pin(MapPinKind::Bed, "Bed", tile);
        }
        for (slot, id, home) in s.list_town_npc_homes() {
            self.housing.push((id, npc_name(id), home.is_some()));
            if let Some(npc) = s.npcs.get(slot) {
                pin(
                    MapPinKind::Npc(id),
                    npc_name(id),
                    world_to_tile(npc.center()),
                );
            }
        }
        for p in s.furniture.pylons.records() {
            let sprite = [4875, 4877, 4880, 4879, 4874, 4876, 4878, 4923, 4951][p.kind as usize];
            pin(MapPinKind::Pylon(sprite), "Pylon", p.tile);
        }
        if self
            .reforge
            .is_some_and(|(i, item, _)| inv.slots[i] != Some(item))
        {
            self.reforge = None;
        }
        if self.reforge.is_none() {
            self.reforge_cost = 0;
        }
    }
    fn map_click(&mut self, driver: &mut GameDriver, pos: Vec2) {
        let s = &mut driver.session;
        if driver.ui.map.mode == MapMode::Fullscreen {
            let center = world_to_tile(player_center(s));
            let (w, h) = (driver.viewport.width, driver.viewport.height);
            let pad = (w.min(h) / 16).min(40) * 2;
            let scale = ((w - pad) as f32 / 640.).min((h - pad) as f32 / 360.);
            let size = Vec2::new((scale * 640.).round(), (scale * 360.).round());
            let origin = (Vec2::new(w as f32, h as f32) - size) * 0.5;
            let pylons = s.furniture.pylons.records();
            let target = pylons.iter().find(|p| {
                let norm = map_position(center, p.tile);
                let delta =
                    pos - origin - Vec2::new(norm.x * (size.x - 1.), norm.y * (size.y - 1.));
                (0.0..=1.0).contains(&norm.x)
                    && (0.0..=1.0).contains(&norm.y)
                    && delta.x.abs() <= 12.
                    && delta.y.abs() <= 12.
            });
            if let Some(to) = target
                && let Some(from) = pylons.iter().min_by_key(|p| {
                    p.tile.x.abs_diff(center.x).pow(2) + p.tile.y.abs_diff(center.y).pow(2)
                })
                && let Err(e) = s.teleport_between_pylons(from.tile, to.tile)
            {
                self.push_chat(e, Color::WHITE);
            }
        }
        driver.ui.map.set_mode(MapMode::Minimap);
    }
}
fn map_position(center: IVec2, tile: IVec2) -> Vec2 {
    Vec2::new(
        0.5 + (tile.x - center.x) as f32 / 320.,
        0.5 + (tile.y - center.y) as f32 / 180.,
    )
}

// Supplemental cells have no exported hit tests. Derive their pitch from
// the renderer's tabs so resizing, recipe rows and boss bars stay aligned.
fn gear_pitch(w: u32, h: u32, scene: &FullUiScene<'_>) -> i32 {
    let y = (h / 5).min(124) as f32;
    (1..=56.min(w))
        .rev()
        .find(|&n| {
            hit_test_equipment_tab(w, h, scene, Vec2::new((w - n) as f32, y))
                == Some(EquipmentTab::Camera)
        })
        .unwrap_or(1) as i32
}
fn hotbar_hit(driver: &GameDriver, pos: Vec2) -> Option<usize> {
    let scale = (driver.viewport.width as f32 / 800.).min(1.);
    let mut x = 20. * scale;
    (0..HOTBAR_SLOTS).find(|&i| {
        let size = if i == driver.session.player.inventory.selected_hotbar {
            scale
        } else {
            scale * 0.75
        };
        let hit = (x..x + 52. * size).contains(&pos.x) && (pos.y - 46. * scale).abs() < 26. * size;
        x += 56. * size;
        hit
    })
}
impl PlayUi {
    fn tooltip_at(&self, driver: &GameDriver, pos: Vec2) -> Option<TooltipCard> {
        let v = self.scene(driver);
        if v.minimap.is_some_and(|m| m.fullscreen) {
            return None;
        }
        let (w, h) = (driver.viewport.width, driver.viewport.height);
        let s = &driver.session;
        let inv = &s.player.inventory;
        let mut price = None;
        let stack = if v.inventory.is_none() {
            inv.slots[hotbar_hit(driver, pos)?]?
        } else if let Some(i) = hit_test_inventory_slot(w, h, &v, pos) {
            inv.slots
                .iter()
                .chain(&inv.armor)
                .chain(&inv.accessories)
                .nth(i)
                .copied()
                .flatten()?
        } else if let Some(i) = hit_test_chest_slot(w, h, &v, pos) {
            v.chest?.items.get(i).copied().flatten()?
        } else if let Some(i) = hit_test_shop_slot(w, h, &v, pos) {
            let item = self.offers[i];
            price = Some(item.price_copper);
            ItemStack::new(ItemId::new(item.item_id).ok()?, 1, 1)
        } else if let Some(i) = hit_test_crafting_slot(w, h, &v, pos) {
            let e = &self.entries[i];
            ItemStack::new(
                ItemId::new(e.output_item).ok()?,
                e.output_stack,
                e.output_stack,
            )
        } else if hit_test_quick_button(w, h, &v, pos) == Some(QuickButton::Trash) {
            inv.trash_slot?
        } else {
            let top = (h / 5).min(124) as i32;
            let p = gear_pitch(w, h, &v);
            let row = (pos.y as i32 - top) / p - 2;
            let col = (w as i32 - 1 - pos.x as i32) / p;
            if (0..10).contains(&row) && (0..=2).contains(&col) {
                let i = row as usize;
                match (self.equipment.tab, col) {
                    (EquipmentTab::Armor, 2) => inv.dye[i]?,
                    (EquipmentTab::Armor, 1) => self.vanity.get(i).copied().flatten()?,
                    (EquipmentTab::Equipment, 0) => self.gear.get(i).copied().flatten()?,
                    (EquipmentTab::Equipment, 1) => self.gear_dyes.get(i).copied().flatten()?,
                    _ => return None,
                }
            } else if v.reforge.is_some()
                && hit_test_reforge_button(w, h, &v, pos + Vec2::new(p as f32, 0.))
            {
                v.reforge?.item?
            } else if v.guide_craft.is_some()
                && (top + 12 * p..top + 13 * p).contains(&(pos.y as i32))
                && pos.x >= (p / 2) as f32
            {
                let col = (pos.x as usize - p as usize / 2) / p as usize;
                if col == 0 {
                    self.guide_sample?
                } else if col < 10 {
                    let e = self.guide_entries.get(self.guide_scroll + col - 1)?;
                    ItemStack::new(
                        ItemId::new(e.output_item).ok()?,
                        e.output_stack,
                        e.output_stack,
                    )
                } else {
                    return None;
                }
            } else {
                return None;
            }
        };
        let id = stack.item_id;
        let mut info = TooltipItemInfo {
            item_id: id.get(),
            name: item_label(id),
            stack: stack.stack,
            favorited: stack.favorited,
            prefix_name: stack
                .prefix
                .and_then(prefix_stats)
                .map(|p| p.name.to_owned()),
            is_shop_item: price.is_some(),
            journey_researched: s
                .progression
                .journey
                .research
                .entry(id)
                .map(|e| (e.sacrificed, e.required)),
            ..Default::default()
        };
        if let Some(d) = s.catalog().and_then(|c| c.item(id)) {
            info.damage = d.damage;
            info.rarity = d.rare;
            info.crit_chance = d.crit.into();
            info.damage_class = if d.mana > 0 {
                DamageClass::Magic
            } else if d.use_ammo > 0 {
                DamageClass::Ranged
            } else {
                DamageClass::Melee
            };
            info.use_time = d.use_time;
            info.knockback = d.knockback;
            info.pick_power = d.pick;
            info.axe_power = d.axe;
            info.hammer_power = d.hammer;
            info.defense = d.defense;
            info.heal_life = d.heal_life;
            info.heal_mana = d.heal_mana;
            info.mana_cost = d.mana.into();
            info.buff_duration_secs = d.buff_time / 60;
            info.equipable = d.accessory || d.defense > 0;
            info.consumable = d.consumable;
            info.ammo = d.ammo > 0;
            info.value_copper = d.value.max(0) as u64;
        }
        if let Some(price) = price {
            info.value_copper = price;
        }
        Some(build_item_tooltip(&info, s.tick))
    }

    fn switch_loadout(&mut self, driver: &mut GameDriver, index: usize) {
        let old = self.equipment.loadout_index;
        if !self.equipment.select_loadout(index) || old == index {
            return;
        }
        let bag = &mut driver.session.player.inventory;
        for i in [old, index] {
            let other = &mut self.loadouts[i];
            std::mem::swap(&mut bag.armor, &mut other.armor);
            std::mem::swap(&mut bag.accessories, &mut other.accessories);
            std::mem::swap(&mut bag.vanity_armor, &mut other.vanity_armor);
            std::mem::swap(&mut bag.vanity_accessories, &mut other.vanity_accessories);
            std::mem::swap(&mut bag.dye, &mut other.dye);
        }
        driver.session.recompute_equipment();
    }
    fn quick(&mut self, driver: &mut GameDriver, button: QuickButton) {
        let s = &mut driver.session;
        let center = player_center(s);
        let inv = &mut s.player.inventory;
        match button {
            QuickButton::Bestiary => self.bestiary.open = true,
            QuickButton::Journey => {
                self.sync_journey(s);
                self.journey.open();
            }
            QuickButton::Sort => sort_slots(&mut inv.slots[HOTBAR_SLOTS..MAIN_SLOTS]),
            QuickButton::Trash => {
                if self.cursor.is_none_or(|i| !i.favorited) {
                    if self.cursor.is_some() {
                        inv.trash_slot = self.cursor.take();
                    } else {
                        self.cursor = inv.trash_slot.take();
                    }
                }
            }
            QuickButton::QuickStack => {
                for chest in &mut s.chests {
                    if (chest_center(chest.position) - center).length_squared()
                        <= (40. * 16_f32).powi(2)
                    {
                        inv.quick_stack_into(&mut chest.items);
                    }
                }
            }
        }
        driver.sync_hud();
    }
    fn panel_click(&mut self, driver: &mut GameDriver, pos: Vec2, right: bool) -> bool {
        if !driver.ui.inventory.open {
            if let Some(i) = hotbar_hit(driver, pos) {
                driver.session.player.inventory.select_hotbar(i);
                driver.sync_hud();
                return true;
            }
            return false;
        }
        let (w, h) = (driver.viewport.width, driver.viewport.height);
        let v = self.scene(driver);
        if let Some(button) = hit_test_quick_button(w, h, &v, pos) {
            self.quick(driver, button);
        } else if let Some(t) = hit_test_equipment_tab(w, h, &v, pos) {
            self.equipment.select_tab(t);
        } else if let Some(i) = hit_test_loadout_tab(w, h, &v, pos) {
            self.switch_loadout(driver, i);
        } else if hit_test_reforge_button(w, h, &v, pos) {
            self.panel_action(driver, PanelAction::Reforge);
        } else if let Some(action) = hit_test_chest_action(w, h, &v, pos) {
            use ChestAction::*;
            let s = &mut driver.session;
            let chest = &mut s.chests[self.chest.open_chest.unwrap()];
            match action {
                LootAll => self.transfer(s, PanelAction::Loot),
                DepositAll => self.transfer(s, PanelAction::Deposit),
                QuickStack => self.transfer(s, PanelAction::Stack),
                Sort => sort_slots(&mut chest.items),
                Rename => {
                    self.chest.begin_rename();
                    self.active_text_field = Some(TextInputTarget::ChestName);
                }
                Close => self.close_panel(driver),
                Restock => {
                    for source in &mut chest.items {
                        if let Some(stack) = source {
                            for dest in s.player.inventory.slots.iter_mut().flatten() {
                                dest.merge_from(stack);
                            }
                            if stack.is_empty() {
                                *source = None;
                            }
                        }
                    }
                }
            }
            driver.sync_hud();
        } else if let Some(action) = hit_test_npc_action(w, h, &v, pos) {
            match (action, self.npc.npc_id.get()) {
                (NpcActionButton::Close, _) => self.close_panel(driver),
                (NpcActionButton::Reforge, 107) => self.panel_action(driver, PanelAction::Reforge),
                (NpcActionButton::Heal, 18) => self.panel_action(driver, PanelAction::Heal),
                (NpcActionButton::Crafting, 22) => self.panel_action(driver, PanelAction::Craft),
                (NpcActionButton::Shop, _) => self.panel_action(driver, PanelAction::Shop),
                (NpcActionButton::Happiness, _) => {
                    let mult = calculate_happiness(self.npc.npc_id, self.biome, &self.neighbors)
                        .price_multiplier;
                    self.npc
                        .set_dialogue(format!("Local price multiplier {mult:.2}"));
                }
                _ => self.npc.set_dialogue("This service is unavailable."),
            }
        } else {
            let p = gear_pitch(w, h, &v);
            let y = pos.y as i32 - (h / 5).min(124) as i32;
            let x = pos.x as i32;
            let left = w as i32 - 4 * p;
            if self.equipment.tab == EquipmentTab::Housing {
                if (left..left + p).contains(&x) && (p..2 * p).contains(&y) {
                    self.equipment.select_housing_tool(None);
                    return true;
                }
                for (i, &(id, _, _)) in self.housing.iter().take(32).enumerate() {
                    if Rect::new(
                        left + (i % 4) as i32 * p,
                        2 * p + (i / 4) as i32 * p * 5 / 4,
                        p as u32,
                        p as u32,
                    )
                    .contains(IVec2::new(x, y))
                    {
                        self.equipment.select_housing_tool(Some(id));
                        return true;
                    }
                }
                if hit_test_inventory_slot(w, h, &v, pos).is_some()
                    || hit_test_chest_slot(w, h, &v, pos).is_some()
                    || hit_test_shop_slot(w, h, &v, pos).is_some()
                    || hit_test_crafting_slot(w, h, &v, pos).is_some()
                {
                    return false;
                }
                let tile = world_to_tile(driver.camera.screen_to_world(pos));
                let s = &mut driver.session;
                if self.equipment.housing_query_mode {
                    let msg = match s.check_housing_at(tile) {
                        Ok(_) => "Suitable housing".into(),
                        Err(e) => format!("Invalid housing ({e:?})"),
                    };
                    self.push_chat(msg, Color::WHITE);
                } else if let Some(id) = self.equipment.selected_npc_banner
                    && let Some((slot, _, _)) =
                        s.list_town_npc_homes().into_iter().find(|v| v.1 == id)
                {
                    let msg = s
                        .assign_npc_home(slot, tile)
                        .map_or_else(|e| e, |()| "Home assigned");
                    self.push_chat(msg, Color::WHITE);
                } else {
                    return false;
                }
            } else if (left + p..left + 4 * p).contains(&x) && (2 * p..12 * p).contains(&y) {
                let row = (y / p - 2) as usize;
                let col = (x - left) / p;
                let inv = &mut driver.session.player.inventory;
                let slot = match (self.equipment.tab, col) {
                    (EquipmentTab::Armor, 1) => inv.dye.get_mut(row),
                    (EquipmentTab::Armor, 2) => inv
                        .vanity_armor
                        .iter_mut()
                        .chain(&mut inv.vanity_accessories)
                        .nth(row),
                    (EquipmentTab::Armor, 3)
                        if row >= 3 && (x - left) % p >= p * 2 / 3 && y % p < p / 3 =>
                    {
                        self.equipment.toggle_accessory(row - 3);
                        return true;
                    }
                    (EquipmentTab::Equipment, 3) => self.gear.get_mut(row),
                    (EquipmentTab::Equipment, 2) => self.gear_dyes.get_mut(row),
                    _ => return false,
                };
                if let Some(slot) = slot
                    && self.cursor.is_none_or(|s| s.stack == 1)
                {
                    click_slot(&mut self.cursor, slot, right);
                }
            } else {
                return false;
            }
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
        let scene = ui.scene(driver);
        let pos = (124..720)
            .flat_map(|y| {
                (0..1280)
                    .step_by(8)
                    .map(move |x| Vec2::new(x as f32, y as f32))
            })
            .find(|&p| {
                if scene.chest.is_some() {
                    hit_test_chest_action(1280, 720, &scene, p)
                        == Some(
                            [
                                ChestAction::LootAll,
                                ChestAction::DepositAll,
                                ChestAction::QuickStack,
                                ChestAction::Close,
                            ][index],
                        )
                } else {
                    hit_test_npc_action(1280, 720, &scene, p)
                        == Some(if ui.npc.npc_id.get() == 18 {
                            NpcActionButton::Heal
                        } else {
                            NpcActionButton::Reforge
                        })
                }
            })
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
        let first = Vec2::new(42., 456.);
        let slot = Vec2::new(42., 166.);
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
        let torch = Vec2::new(42., 480.);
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
        ui.click(&mut driver, Vec2::new(42., 166.), true);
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
        ui.click(&mut driver, Vec2::new(42., 166.), false);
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
    fn workshop_requests_use_absolute_mod_indices_and_leave_resource_packs_local() {
        use tr_ui::menus::WorkshopPack;
        let (mut ui, mut driver) = game();
        ui.set_screen(AppScreen::Workshop);
        let pack = WorkshopPack {
            name: "Test".into(),
            enabled: true,
        };
        ui.menu.workshop.resource_packs.push(pack.clone());
        ui.menu.workshop.mod_packs = vec![pack; 6];
        ui.click(&mut driver, Vec2::new(390., 200.), false);
        assert!(!ui.menu.workshop.resource_packs[0].enabled);
        assert_eq!(ui.take_request(), None);
        ui.click(&mut driver, Vec2::new(500., 120.), false);
        ui.handle_menu_input(&mut driver, MenuInput::Down);
        ui.handle_menu_input(&mut driver, MenuInput::Confirm);
        assert_eq!(ui.take_request(), Some(PlayRequest::ToggleMod(0)));
        assert!(ui.menu.workshop.mod_packs[0].enabled);
        ui.click(&mut driver, Vec2::new(1080., 224.), false);
        assert_eq!(ui.take_request(), None);
        assert!(ui.scroll(2));
        for (x, y, request) in [
            (940., 240., PlayRequest::ToggleMod(2)),
            (
                1080.,
                224.,
                PlayRequest::MoveModPriority {
                    index: 2,
                    delta: -1,
                },
            ),
            (
                1080.,
                270.,
                PlayRequest::MoveModPriority { index: 2, delta: 1 },
            ),
            (775., 675., PlayRequest::ReloadMods),
        ] {
            assert!(ui.click(&mut driver, Vec2::new(x, y), false));
            assert_eq!(ui.take_request(), Some(request));
        }
    }

    #[test]
    fn keyboard_and_pointer_share_title_world_settings_and_pause_navigation() {
        use MenuInput::*;
        let (mut ui, mut driver) = game();
        ui.show_title(&mut driver, "Test");
        assert!(ui.click(&mut driver, Vec2::new(640., 267.), false));
        assert_eq!(ui.screen(), AppScreen::CharacterSelect);
        ui.handle_menu_input(&mut driver, Confirm);
        assert_eq!(ui.screen(), AppScreen::CharacterCreate);
        ui.screen_hit(&mut driver, ScreenHit::CharCreateNameField, false);
        for ch in "Test星x".chars() {
            ui.handle_text_input(ch);
        }
        ui.handle_backspace();
        ui.handle_menu_input(&mut driver, Confirm);
        ui.handle_menu_input(&mut driver, Confirm);
        assert!(
            matches!(ui.take_request(),Some(PlayRequest::CreateCharacter(c)) if c.name=="Test星")
        );
        assert!(ui.menu.characters.is_empty());
        ui.set_screen(AppScreen::InGame);
        driver.paused = false;
        for key in [Back, Down, Confirm] {
            ui.handle_menu_input(&mut driver, key);
        }
        assert_eq!(ui.take_request(), Some(PlayRequest::SaveAndQuit));
    }
    #[test]
    fn hover_and_bestiary_use_the_rendered_slots() {
        let (mut ui, mut driver) = game();
        driver.session.player.inventory.slots[0] = Some(item(8, 4));
        driver.ui.inventory.open = true;
        ui.update(&mut driver, false, Vec2::new(36., 160.));
        assert!(
            ui.scene(&driver).tooltip.unwrap().lines[0]
                .text
                .contains("8")
        );
        let card = ui.bestiary.entries[0].npc_id;
        driver
            .session
            .progression
            .bestiary
            .register_kill(NpcId::new(card).unwrap(), false);
        assert!(ui.click(&mut driver, Vec2::new(36., 340.), false));
        ui.update(&mut driver, false, Vec2::ZERO);
        assert!(ui.bestiary.open);
        assert_eq!(ui.bestiary.entries[0].kills, 1);
        assert!(ui.hovered_tooltip.is_none());
        ui.handle_menu_input(&mut driver, MenuInput::Back);
        assert!(!ui.bestiary.open && !driver.paused);
    }
    #[test]
    fn journey_only_duplicates_researched_items() {
        let (mut ui, mut driver) = game();
        let id = item(8, 1).item_id;
        driver.session.difficulty = DifficultyMode::Journey;
        driver
            .session
            .progression
            .journey
            .research
            .sacrifice(id, 1, 1);
        ui.update(&mut driver, false, Vec2::ZERO);
        ui.journey.open();
        ui.screen_hit(&mut driver, ScreenHit::JourneyDuplicateItem(8), true);
        ui.screen_hit(&mut driver, ScreenHit::JourneyTimeFreeze, false);
        assert_eq!(driver.session.player.inventory.count_item(id), 1);
        assert!(driver.session.progression.journey.powers.time_frozen);
        driver.session.difficulty = DifficultyMode::Classic;
        ui.screen_hit(&mut driver, ScreenHit::JourneyDuplicateItem(8), true);
        assert_eq!(driver.session.player.inventory.count_item(id), 1);
    }
}
