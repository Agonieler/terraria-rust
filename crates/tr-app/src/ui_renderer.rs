//! Screen-space panels for the software compositor. All coordinates are viewport
//! pixels. Hit tests take the same viewport dimensions and scene as the draw.
#![forbid(unsafe_code)]

use crate::font_renderer::{VanillaFont, draw_nine_slice};
use crate::texture_cache::TextureCache;
use std::io;
use tr_core::{Color, IVec2, Rect, Vec2};
use tr_render::software::{RgbaImage, Sprite};
use tr_sim::inventory::{
    ARMOR_SLOTS, COIN_SLOTS, HOTBAR_SLOTS, ItemStack, MAIN_SLOTS, PlayerInventory,
    TOTAL_INVENTORY_SLOTS,
};
use tr_ui::hud::{InfoAccessoryRow, LIFE_PER_HEART, MANA_PER_STAR, MAX_MANA_STARS, MAX_RED_HEARTS};
use tr_ui::menus::{ChatLine, EquipmentPanelState, EquipmentTab, NpcActionButton};
use tr_ui::settings::ResourceBarStyle;
use tr_ui::tooltip::{TooltipCard, format_coins};
use tr_ui::touch::{ButtonAction, ControlLayout, DEFAULT_LAYOUT_OPACITY};

#[derive(Clone, Copy, Debug)]
pub struct InventoryView<'a> {
    pub inventory: &'a PlayerInventory,
    pub cursor_item: Option<ItemStack>,
    pub cursor_screen: Vec2,
    pub hovered_slot: Option<usize>,
    pub open: bool,
}

#[derive(Clone, Debug)]
pub struct CraftingEntryView {
    pub recipe_index: usize,
    pub output_item: u16,
    pub output_stack: u16,
    pub ingredients: Vec<(u16, u16)>,
    pub can_craft: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CraftingPanelView<'a> {
    pub entries: &'a [CraftingEntryView],
    /// Index in entries, independent of the recipe catalog and scroll offset.
    pub selected: usize,
    pub scroll_offset: usize,
    pub open: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ChestPanelView<'a> {
    pub title: &'a str,
    pub items: &'a [Option<ItemStack>],
    pub open: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ShopItemView {
    pub item_id: u16,
    pub price_copper: u64,
    pub affordable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct NpcShopPanelView<'a> {
    pub npc_name: &'a str,
    pub dialogue: &'a str,
    pub items: &'a [ShopItemView],
    pub open: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MinimapView<'a> {
    pub width: u32,
    pub height: u32,
    /// Tightly packed straight-alpha RGBA8, top row first.
    pub rgba: &'a [u8],
    pub player_norm: Vec2,
    pub fullscreen: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuButtonView<'a> {
    pub label: &'a str,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MenuOverlayView<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub buttons: &'a [MenuButtonView<'a>],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BossBarView<'a> {
    pub name: &'a str,
    pub head_id: u16,
    pub health: u32,
    pub max_health: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EventBarView<'a> {
    pub title: &'a str,
    /// Completed fraction, clamped to 0..=1.
    pub progress: f32,
    pub wave: Option<u8>,
    pub points: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HudOverlayView<'a> {
    pub life: u32,
    pub max_life: u32,
    pub mana: u32,
    pub max_mana: u32,
    pub life_fruit: u8,
    pub resource_style: ResourceBarStyle,
    pub selected_item_name: &'a str,
    /// Buff ID and remaining game ticks (60 per second).
    pub buffs: &'a [(u16, u32)],
    pub boss_bar: Option<BossBarView<'a>>,
    pub event_bar: Option<EventBarView<'a>>,
    pub info_rows: &'a [InfoAccessoryRow],
    pub hotbar_locked: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EquipmentPanelView<'a> {
    pub tab: EquipmentTab,
    pub loadout_index: usize,
    pub defense: i32,
    pub armor: &'a [Option<ItemStack>],
    pub accessories: &'a [Option<ItemStack>],
    /// Armor rows followed by accessory rows.
    pub vanity: &'a [Option<ItemStack>],
    pub dye: &'a [Option<ItemStack>],
    pub accessory_visible: &'a [bool],
    /// Pet, light pet, minecart, mount and hook slots.
    pub equipment: &'a [Option<ItemStack>],
    /// Head ID, name and housed status.
    pub housing_npcs: &'a [(u16, &'a str, bool)],
    pub housing_query_mode: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ReforgePanelView<'a> {
    pub item: Option<ItemStack>,
    pub cost_copper: u64,
    pub prefix_preview: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GuideCraftView<'a> {
    pub sample_item: Option<ItemStack>,
    pub recipes: &'a [CraftingEntryView],
    pub scroll_offset: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ChatBoxView<'a> {
    /// Oldest first, including expired history when open.
    pub lines: &'a [ChatLine],
    pub open: bool,
    pub input: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DeathOverlayView<'a> {
    pub message: &'a str,
    pub coins_dropped_copper: u64,
    pub respawn_seconds: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapPinKind {
    Npc(u16),
    Spawn,
    Bed,
    Death,
    /// Item sprite ID for this pylon type.
    Pylon(u16),
}

#[derive(Clone, Copy, Debug)]
pub struct MapPinView<'a> {
    pub kind: MapPinKind,
    /// Normalized like MinimapView::player_norm.
    pub position: Vec2,
    pub label: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QuickButtonsView {
    pub journey: bool,
    pub trash: Option<ItemStack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickButton {
    Bestiary,
    Journey,
    Sort,
    QuickStack,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChestAction {
    LootAll,
    DepositAll,
    QuickStack,
    Restock,
    Sort,
    Rename,
    Close,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FullUiScene<'a> {
    pub inventory: Option<InventoryView<'a>>,
    pub crafting: Option<CraftingPanelView<'a>>,
    pub chest: Option<ChestPanelView<'a>>,
    pub shop: Option<NpcShopPanelView<'a>>,
    pub minimap: Option<MinimapView<'a>>,
    pub menu: Option<MenuOverlayView<'a>>,
    pub touch_layout: Option<&'a ControlLayout>,
    pub hud: Option<HudOverlayView<'a>>,
    pub equipment: Option<EquipmentPanelView<'a>>,
    pub reforge: Option<ReforgePanelView<'a>>,
    pub guide_craft: Option<GuideCraftView<'a>>,
    pub chat: Option<ChatBoxView<'a>>,
    pub death: Option<DeathOverlayView<'a>>,
    /// Anchored at InventoryView::cursor_screen, or the viewport center without a cursor.
    pub tooltip: Option<&'a TooltipCard>,
    pub map_pins: &'a [MapPinView<'a>],
    pub quick_buttons: Option<QuickButtonsView>,
}

const COLUMNS: usize = 10;
const STORAGE: usize = COLUMNS * 4;
const VISIBLE_SLOTS: usize = TOTAL_INVENTORY_SLOTS + ARMOR_SLOTS + 5;

struct Layout {
    width: i32,
    pitch: i32,
    top: i32,
    quick_y: i32,
    reforge_y: i32,
    guide_y: i32,
    chest_y: i32,
    shop_y: i32,
    craft_y: i32,
}

impl Layout {
    fn new(width: u32, height: u32, ui: &FullUiScene<'_>) -> Self {
        // Measure in half rows so headers, the dialogue line and the equipment
        // column are accounted for before choosing a single integer pitch.
        let inventory = ui.inventory.is_some_and(|v| v.open);
        let chest = ui.chest.is_some_and(|v| v.open);
        let shop = ui.shop.is_some_and(|v| v.open);
        let craft = ui.crafting.filter(|v| v.open);
        let mut rows = if inventory { 11 } else { 0 };
        let quick_start = rows;
        if ui.quick_buttons.is_some() {
            rows += 2;
        }
        let chest_start = rows + 1;
        if chest {
            rows += 9;
        }
        let shop_start = rows + 2;
        if shop {
            rows += 10;
        }
        let craft_start = rows + 1;
        if let Some(panel) = craft {
            let n = panel
                .entries
                .get(panel.selected)
                .map_or(0, |e| e.ingredients.len());
            let ingredient_rows = n.div_ceil(COLUMNS).max(1).min(height as usize);
            rows += 3 + 2 * ingredient_rows as i32;
        }
        let reforge_start = rows + 1;
        if ui.reforge.is_some() {
            rows += 3;
        }
        let guide_start = rows + 1;
        if ui.guide_craft.is_some() {
            rows += 3;
        }
        if ui.equipment.is_some() {
            rows = rows.max(25);
        } else if inventory {
            rows = rows.max(17);
        }
        let mut columns = if chest || shop {
            14
        } else if inventory {
            13
        } else {
            11
        };
        columns += if ui.equipment.is_some() {
            4
        } else {
            i32::from(inventory)
        };
        if ui.minimap.is_some_and(|m| !m.fullscreen) && rows > 0 {
            columns += 3;
        }
        // Leave the center of the world and the lower touch controls visible.
        if inventory && craft.is_some() && !chest && !shop {
            rows = rows.max(31);
        }
        // Reserve separate strips for resources/buffs and progress bars.
        let top = if ui.hud.is_some() {
            (height / 5).min(124)
        } else {
            0
        };
        let bottom = if ui
            .hud
            .is_some_and(|v| v.boss_bar.is_some() || v.event_bar.is_some())
        {
            (height / 6).min(76)
        } else {
            0
        };
        let pitch = (width as i32 / columns)
            .min((height - top - bottom) as i32 / ((rows + 2) / 2))
            .clamp(1, 56);
        let top = top as i32;
        let at = |half_row| top + half_row * pitch / 2;
        Self {
            width: width as i32,
            pitch,
            top,
            quick_y: at(quick_start),
            chest_y: at(chest_start),
            shop_y: at(shop_start),
            craft_y: at(craft_start),
            reforge_y: at(reforge_start),
            guide_y: at(guide_start),
        }
    }

    fn tab(&self, i: usize) -> Rect {
        self.cell(self.width - (4 - i as i32) * self.pitch, self.top)
    }

    fn loadout(&self, i: usize) -> Rect {
        self.cell(self.tab(i).x, self.top + self.pitch)
    }

    fn gear(&self, column: usize, row: usize) -> Rect {
        self.cell(
            self.tab(column + 1).x,
            self.top + (2 + row as i32) * self.pitch,
        )
    }

    fn hammer(&self) -> Rect {
        self.grid(self.reforge_y, 1)
    }

    fn action(&self, top: i32, i: usize, count: usize) -> Rect {
        let p = self.pitch;
        let y = |row: usize| top + 4 * p * row as i32 / count as i32;
        Rect::new(
            11 * p,
            y(i),
            (5 * p / 2) as u32,
            (y(i + 1) - y(i) - 2).max(1) as u32,
        )
    }

    fn cell(&self, x: i32, y: i32) -> Rect {
        let side = (self.pitch - (self.pitch / 13).max(1)).max(1) as u32;
        Rect::new(x, y, side, side)
    }

    fn grid(&self, top: i32, index: usize) -> Rect {
        self.cell(
            self.pitch / 2 + (index % COLUMNS) as i32 * self.pitch,
            top + (index / COLUMNS) as i32 * self.pitch,
        )
    }

    fn inventory(&self, index: usize) -> Rect {
        let p = self.pitch;
        if index < MAIN_SLOTS {
            self.grid(self.top + p / 2, index)
        } else if index < TOTAL_INVENTORY_SLOTS {
            let k = index - MAIN_SLOTS;
            self.cell(
                p / 2 + (COLUMNS + k / COIN_SLOTS) as i32 * p,
                self.top + p / 2 + (k % COIN_SLOTS) as i32 * p,
            )
        } else {
            self.cell(
                self.width - p - p / 2,
                self.top + p / 2 + (index - TOTAL_INVENTORY_SLOTS) as i32 * p,
            )
        }
    }

    fn header(&self, top: i32) -> Rect {
        Rect::new(
            self.pitch / 2,
            top - self.pitch / 2,
            self.pitch as u32 * COLUMNS as u32,
            (self.pitch / 2) as u32,
        )
    }
}

fn menu_row(w: u32, h: u32, count: usize, row: usize) -> Rect {
    // Two leading rows for the title/subtitle and one for outer margins.
    let count = count.min(h as usize) as u32;
    let pitch = (h / (count + 3)).clamp(1, 54);
    let width = (w - w / 6).min(336);
    let top = (h as i32 - ((count + 2) * pitch) as i32) / 2;
    Rect::new(
        ((w - width) / 2) as i32,
        top + (row as i32) * pitch as i32,
        width,
        pitch - pitch / 8,
    )
}

fn point(w: u32, h: u32, pos: Vec2) -> Option<IVec2> {
    (pos.x >= 0. && pos.y >= 0. && pos.x < w as f32 && pos.y < h as f32)
        .then(|| IVec2::new(pos.x as i32, pos.y as i32))
}

fn panel_hit(
    w: u32,
    h: u32,
    ui: &FullUiScene<'_>,
    pos: Vec2,
    count: usize,
    rect: impl Fn(&Layout, usize) -> Rect,
) -> Option<usize> {
    let pixel = point(w, h, pos)?;
    if ui.menu.is_some()
        || ui.death.is_some()
        || ui.chat.is_some_and(|v| v.open)
        || ui.minimap.is_some_and(|m| m.fullscreen)
    {
        return None;
    }
    let layout = Layout::new(w, h, ui);
    (0..count).find(|&i| rect(&layout, i).contains(pixel))
}

/// Main 0..50, coins 50..54, ammo 54..58, armor 58..61, accessories 61..66.
pub fn hit_test_inventory_slot(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    ui.inventory.filter(|v| v.open)?;
    if let Some(v) = ui.equipment {
        let extra = if v.tab == EquipmentTab::Armor {
            armor_rows(v)
        } else {
            0
        };
        panel_hit(w, h, ui, pos, TOTAL_INVENTORY_SLOTS + extra, |l, i| {
            if i < TOTAL_INVENTORY_SLOTS {
                l.inventory(i)
            } else {
                l.gear(2, i - TOTAL_INVENTORY_SLOTS)
            }
        })
    } else {
        panel_hit(w, h, ui, pos, VISIBLE_SLOTS, Layout::inventory)
    }
}

/// Absolute index in the entries slice, including the scroll offset.
pub fn hit_test_crafting_slot(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    let v = ui.crafting.filter(|v| v.open)?;
    let count = v.entries.len().saturating_sub(v.scroll_offset).min(COLUMNS);
    panel_hit(w, h, ui, pos, count, |l, i| l.grid(l.craft_y, i)).map(|i| i + v.scroll_offset)
}

/// All 40 boxes are valid drop targets, including empty slots.
pub fn hit_test_chest_slot(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    ui.chest.filter(|v| v.open)?;
    panel_hit(w, h, ui, pos, STORAGE, |l, i| l.grid(l.chest_y, i))
}

/// Only occupied shop boxes are purchase targets.
pub fn hit_test_shop_slot(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    let shop = ui.shop.filter(|v| v.open)?;
    panel_hit(w, h, ui, pos, STORAGE.min(shop.items.len()), |l, i| {
        l.grid(l.shop_y, i)
    })
}

pub fn hit_test_menu_button(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    let pixel = point(w, h, pos)?;
    let count = ui.menu?.buttons.len();
    (0..count.min(h as usize)).find(|&i| menu_row(w, h, count, i + 2).contains(pixel))
}

const TABS: [(EquipmentTab, &str); 4] = [
    (EquipmentTab::Armor, "Armor"),
    (EquipmentTab::Equipment, "Equip"),
    (EquipmentTab::Housing, "House"),
    (EquipmentTab::Camera, "Camera"),
];
const CHEST_ACTIONS: [(ChestAction, &str); 7] = [
    (ChestAction::LootAll, "Loot All"),
    (ChestAction::DepositAll, "Deposit All"),
    (ChestAction::QuickStack, "Quick Stack"),
    (ChestAction::Restock, "Restock"),
    (ChestAction::Sort, "Sort Items"),
    (ChestAction::Rename, "Rename"),
    (ChestAction::Close, "Close"),
];
const NPC_ACTIONS: [(NpcActionButton, &str); 6] = [
    (NpcActionButton::Shop, "Shop"),
    (NpcActionButton::Heal, "Heal"),
    (NpcActionButton::Reforge, "Reforge"),
    (NpcActionButton::Crafting, "Crafting"),
    (NpcActionButton::Happiness, "Happiness"),
    (NpcActionButton::Close, "Close"),
];

fn armor_rows(v: EquipmentPanelView<'_>) -> usize {
    ARMOR_SLOTS
        + v.accessories
            .len()
            .clamp(5, tr_sim::inventory::ACCESSORY_SLOTS)
}

fn quick_actions(v: QuickButtonsView) -> impl Iterator<Item = QuickButton> {
    use QuickButton::*;
    [Bestiary, Journey, Sort, QuickStack, Trash]
        .into_iter()
        .filter(move |&b| b != Journey || v.journey)
}

pub fn hit_test_equipment_tab(
    w: u32,
    h: u32,
    ui: &FullUiScene<'_>,
    pos: Vec2,
) -> Option<EquipmentTab> {
    ui.equipment?;
    panel_hit(w, h, ui, pos, TABS.len(), Layout::tab).map(|i| TABS[i].0)
}

pub fn hit_test_loadout_tab(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    ui.equipment.filter(|v| v.tab == EquipmentTab::Armor)?;
    panel_hit(
        w,
        h,
        ui,
        pos,
        EquipmentPanelState::LOADOUT_COUNT,
        Layout::loadout,
    )
}

pub fn hit_test_reforge_button(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> bool {
    ui.reforge.is_some() && panel_hit(w, h, ui, pos, 1, |l, _| l.hammer()).is_some()
}

pub fn hit_test_quick_button(
    w: u32,
    h: u32,
    ui: &FullUiScene<'_>,
    pos: Vec2,
) -> Option<QuickButton> {
    let v = ui.quick_buttons?;
    let i = panel_hit(w, h, ui, pos, quick_actions(v).count(), |l, i| {
        l.grid(l.quick_y, i)
    })?;
    quick_actions(v).nth(i)
}

pub fn hit_test_chest_action(
    w: u32,
    h: u32,
    ui: &FullUiScene<'_>,
    pos: Vec2,
) -> Option<ChestAction> {
    ui.chest.filter(|v| v.open)?;
    panel_hit(w, h, ui, pos, CHEST_ACTIONS.len(), |l, i| {
        l.action(l.chest_y, i, CHEST_ACTIONS.len())
    })
    .map(|i| CHEST_ACTIONS[i].0)
}

pub fn hit_test_npc_action(
    w: u32,
    h: u32,
    ui: &FullUiScene<'_>,
    pos: Vec2,
) -> Option<NpcActionButton> {
    ui.shop.filter(|v| v.open)?;
    panel_hit(w, h, ui, pos, NPC_ACTIONS.len(), |l, i| {
        l.action(l.shop_y, i, NPC_ACTIONS.len())
    })
    .map(|i| NPC_ACTIONS[i].0)
}

const GOLD: Color = Color::rgb(255, 210, 104);
const ICE: Color = Color::rgb(178, 218, 255);
const NAVY: Color = Color::rgba(12, 24, 59, 219);
const DIM: Color = Color::rgba(6, 10, 32, 166);
const RED: Color = Color::rgb(255, 134, 127);

fn inset(r: Rect, n: u32) -> Rect {
    Rect::new(
        r.x + n as i32,
        r.y + n as i32,
        r.width.saturating_sub(n * 2),
        r.height.saturating_sub(n * 2),
    )
}

fn outline(image: &mut RgbaImage, r: Rect, color: Color) {
    if r.is_empty() {
        return;
    }
    for y in [r.y, r.bottom() as i32 - 1] {
        image.fill_rect(Rect::new(r.x, y, r.width, 1), color);
    }
    for x in [r.x, r.right() as i32 - 1] {
        image.fill_rect(Rect::new(x, r.y + 1, 1, r.height.saturating_sub(2)), color);
    }
}

// Measure the same face that paints the glyphs. The font cache provides
// a synthetic atlas when the selected content tree has no font.
fn text_in(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    r: Rect,
    font: VanillaFont,
    text: &str,
    color: Color,
    left: bool,
) {
    if r.is_empty() || text.is_empty() {
        return;
    }
    let fonts = cache.font_cache();
    let (w, h) = fonts.measure_text(font, text, 1.);
    let limit = if font == VanillaFont::DeathText {
        1.5
    } else {
        1.
    };
    let limit = if fonts.get(font).is_some() {
        limit
    } else if font == VanillaFont::DeathText {
        10.
    } else {
        2.
    };
    let scale = (r.width as f32 / w.max(1.))
        .min(r.height as f32 / h.max(1.))
        .min(limit);
    let x = if left {
        r.x as f32
    } else {
        r.x as f32 + (r.width as f32 - w * scale) * 0.5
    };
    let y = r.y as f32 + (r.height as f32 - h * scale) * 0.5;
    fonts.draw_text_outlined(
        image,
        font,
        text,
        x.round(),
        y.round(),
        scale,
        color,
        Color {
            a: color.a,
            ..Color::BLACK
        },
    );
}

fn label(image: &mut RgbaImage, cache: &mut TextureCache, r: Rect, text: &str, color: Color) {
    text_in(image, cache, r, VanillaFont::MouseText, text, color, false);
}

fn menu(image: &mut RgbaImage, cache: &mut TextureCache, view: MenuOverlayView<'_>) {
    let (w, h) = (image.width, image.height);
    image.fill_rect(image.bounds(), DIM);
    let row = |i| menu_row(w, h, view.buttons.len(), i);
    let title = Rect::new(0, row(0).y, w, row(0).height);
    let sub = Rect::new(0, row(1).y, w, row(1).height);
    label(image, cache, title, view.title, GOLD);
    label(image, cache, sub, view.subtitle, ICE);
    for (i, b) in view.buttons.iter().take(h as usize).enumerate() {
        let r = row(i + 2);
        let edge = if b.selected {
            GOLD
        } else {
            Color::rgb(84, 126, 191)
        };
        image.fill_rect(
            r,
            if b.selected {
                Color::rgba(52, 72, 136, 242)
            } else {
                NAVY
            },
        );
        outline(image, r, edge);
        if b.selected {
            outline(image, inset(r, 2), Color::rgb(173, 119, 54));
        }
        label(
            image,
            cache,
            inset(r, 3),
            b.label,
            if b.selected { GOLD } else { Color::WHITE },
        );
    }
}

fn blit(image: &mut RgbaImage, tex: &RgbaImage, dst: Rect, tint: Color) {
    image.blit_sprite_tinted(
        tex,
        tex.bounds(),
        dst,
        Sprite {
            tint,
            ..Sprite::default()
        },
    );
}

fn fit(r: Rect, w: u32, h: u32) -> Rect {
    if r.is_empty() || w == 0 || h == 0 {
        return Rect::new(r.x, r.y, 0, 0);
    }
    let scale = (r.width as f64 / w as f64).min(r.height as f64 / h as f64);
    let width = ((w as f64 * scale).round() as u32).clamp(1, r.width.max(1));
    let height = ((h as f64 * scale).round() as u32).clamp(1, r.height.max(1));
    Rect::new(
        r.x + ((r.width - width) / 2) as i32,
        r.y + ((r.height - height) / 2) as i32,
        width,
        height,
    )
}

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Back {
    Bag,
    Highlight,
    Coins,
    Ammo,
    Gear,
    Storage,
    Shop,
    Vanity,
    Dye,
    Trash,
    Favorite,
}

struct Panels<'a> {
    image: &'a mut RgbaImage,
    cache: &'a mut TextureCache,
}

impl Panels<'_> {
    fn label(&mut self, r: Rect, text: &str, color: Color) {
        label(self.image, self.cache, r, text, color);
    }
    fn left(&mut self, r: Rect, text: &str, color: Color) {
        text_in(
            self.image,
            self.cache,
            r,
            VanillaFont::MouseText,
            text,
            color,
            true,
        );
    }

    fn panel(&mut self, r: Rect, edge: Color) -> io::Result<()> {
        if let Some(tex) = optional(self.cache.ui_path("UI/PanelBackground.xnb"))? {
            draw_nine_slice(self.image, tex, r, 12, Color::rgba(34, 52, 110, 230));
        } else {
            self.image.fill_rect(r, NAVY);
        }
        if let Some(tex) = optional(self.cache.ui_path("UI/PanelBorder.xnb"))? {
            draw_nine_slice(self.image, tex, r, 12, edge);
        } else {
            outline(self.image, r, edge);
        }
        Ok(())
    }

    fn background(&mut self, r: Rect, kind: Back) -> io::Result<()> {
        let (name, edge) = match kind {
            Back::Bag => ("Inventory_Back", Color::rgb(92, 132, 209)),
            Back::Highlight => ("Inventory_Back14", GOLD),
            Back::Coins => ("Inventory_Back2", Color::rgb(221, 173, 86)),
            Back::Ammo => ("Inventory_Back3", Color::rgb(116, 200, 183)),
            Back::Gear => ("Inventory_Back3", Color::rgb(170, 156, 235)),
            Back::Storage => ("Inventory_Back5", Color::rgb(69, 103, 169)),
            Back::Shop => ("Inventory_Back6", ICE),
            Back::Vanity => ("Inventory_Back8", Color::rgb(229, 161, 212)),
            Back::Dye => ("Inventory_Back12", Color::rgb(136, 202, 204)),
            Back::Trash => ("Inventory_Back7", RED),
            Back::Favorite => ("Inventory_Back10", GOLD),
        };
        if let Some(tex) = optional(self.cache.ui(name))? {
            blit(self.image, tex, r, Color::WHITE);
        } else {
            let fill = match kind {
                Back::Highlight => Color::rgba(120, 89, 43, 222),
                Back::Storage => NAVY,
                _ => Color::rgba(39, 63, 132, 196),
            };
            self.image.fill_rect(r, fill);
            outline(self.image, r, edge);
            outline(self.image, inset(r, 1), Color { a: 90, ..edge });
        }
        Ok(())
    }

    fn card(&mut self, r: Rect, back: Back, stack: Option<ItemStack>) -> io::Result<()> {
        let favorite = stack.is_some_and(|s| s.favorited);
        self.background(
            r,
            if favorite && back != Back::Highlight {
                Back::Favorite
            } else {
                back
            },
        )?;
        self.stack(r, stack)
    }

    fn icon(&mut self, r: Rect, id: u16) -> io::Result<()> {
        if r.is_empty() {
            return Ok(());
        }
        if let Some(tex) = optional(self.cache.item(id))? {
            blit(self.image, tex, fit(r, tex.width, tex.height), Color::WHITE);
        } else {
            let color = match id {
                74 => Color::rgb(178, 243, 244),
                73 => GOLD,
                72 => Color::rgb(218, 224, 245),
                71 => Color::rgb(239, 141, 84),
                _ => Color::rgb(120 + (id % 127) as u8, 195, 240),
            };
            let d = r.width.min(r.height);
            let box_rect = fit(r, 1, 1);
            if (71..=74).contains(&id) {
                circle(
                    self.image,
                    Vec2::new(
                        box_rect.x as f32 + (d - 1) as f32 / 2.,
                        box_rect.y as f32 + (d - 1) as f32 / 2.,
                    ),
                    d as f32 / 2.,
                    color,
                    Color::rgb(100, 74, 54),
                );
            } else {
                let badge = inset(box_rect, d / 6);
                self.image.fill_rect(badge, color);
                outline(self.image, badge, Color::WHITE);
                text_in(
                    self.image,
                    self.cache,
                    badge,
                    VanillaFont::ItemStack,
                    &id.to_string(),
                    NAVY,
                    false,
                );
            }
        }
        Ok(())
    }

    fn count(&mut self, r: Rect, n: u16) {
        let h = (r.height * 2 / 5).max(7).min(r.height);
        let dst = Rect::new(
            r.x + 2,
            r.bottom() as i32 - h as i32 - 1,
            r.width.saturating_sub(4),
            h,
        );
        text_in(
            self.image,
            self.cache,
            dst,
            VanillaFont::ItemStack,
            &n.to_string(),
            Color::WHITE,
            true,
        );
    }

    fn item(&mut self, r: Rect, id: u16, count: u16, ingredient: bool) -> io::Result<()> {
        if count > 0 {
            self.icon(inset(r, r.width / 6), id)?;
            if (count > 1 || ingredient) && r.width >= 9 {
                self.count(r, count);
            }
        }
        Ok(())
    }

    fn stack(&mut self, r: Rect, stack: Option<ItemStack>) -> io::Result<()> {
        if let Some(s) = stack {
            self.item(r, s.item_id.get(), s.stack, false)?;
        }
        Ok(())
    }

    fn heading(&mut self, r: Rect, text: &str, color: Color) {
        self.image.fill_rect(r, NAVY);
        self.label(inset(r, 3.min(r.height / 4)), text, color);
    }

    fn inventory(
        &mut self,
        l: &Layout,
        v: InventoryView<'_>,
        separate_gear: bool,
    ) -> io::Result<()> {
        let inv = v.inventory;
        self.heading(l.header(l.top + l.pitch / 2), "Inventory", ICE);
        for (i, name, short) in [
            (MAIN_SLOTS, "Coins", "$"),
            (MAIN_SLOTS + COIN_SLOTS, "Ammo", "A"),
            (TOTAL_INVENTORY_SLOTS, "Gear", "G"),
        ] {
            if separate_gear && i == TOTAL_INVENTORY_SLOTS {
                continue;
            }
            let rect = l.inventory(i);
            let name = if (rect.width as usize + 1) / 6 >= name.len() {
                name
            } else {
                short
            };
            self.heading(
                Rect::new(rect.x, l.top, rect.width, (rect.y - l.top) as u32),
                name,
                GOLD,
            );
        }
        let slots = inv.slots.iter().chain(&inv.armor).chain(&inv.accessories);
        for (i, &stack) in slots
            .take(if separate_gear {
                TOTAL_INVENTORY_SLOTS
            } else {
                VISIBLE_SLOTS
            })
            .enumerate()
        {
            let r = l.inventory(i);
            let kind =
                if v.hovered_slot == Some(i) || (i < HOTBAR_SLOTS && inv.selected_hotbar == i) {
                    Back::Highlight
                } else if i < MAIN_SLOTS {
                    Back::Bag
                } else if i < MAIN_SLOTS + COIN_SLOTS {
                    Back::Coins
                } else if i < TOTAL_INVENTORY_SLOTS {
                    Back::Ammo
                } else {
                    Back::Gear
                };
            self.card(r, kind, stack)?;
            if v.hovered_slot == Some(i) {
                outline(self.image, r, GOLD);
            }
        }
        Ok(())
    }

    fn crafting(&mut self, l: &Layout, v: CraftingPanelView<'_>) -> io::Result<()> {
        let total = v.entries.len();
        let heading = if total > COLUMNS {
            format!(
                "Crafting  {}-{} / {total}",
                v.scroll_offset.saturating_add(1),
                v.scroll_offset.saturating_add(COLUMNS).min(total)
            )
        } else {
            "Crafting".to_owned()
        };
        self.heading(l.header(l.craft_y), &heading, ICE);
        for (i, e) in v
            .entries
            .iter()
            .skip(v.scroll_offset)
            .take(COLUMNS)
            .enumerate()
        {
            let r = l.grid(l.craft_y, i);
            let selected = i + v.scroll_offset == v.selected;
            self.background(r, if selected { Back::Highlight } else { Back::Bag })?;
            self.item(r, e.output_item, e.output_stack, false)?;
            if !e.can_craft {
                self.image.fill_rect(r, DIM);
            }
            if selected {
                outline(self.image, r, GOLD);
            }
        }
        if let Some(e) = v.entries.get(v.selected) {
            for (i, &(id, count)) in e.ingredients.iter().enumerate() {
                let r = l.grid(l.craft_y + l.pitch, i);
                if r.y >= self.image.height as i32 {
                    break;
                }
                self.background(r, Back::Storage)?;
                self.item(r, id, count, true)?;
            }
        }
        Ok(())
    }

    fn storage<T>(&mut self, l: &Layout, top: i32, actions: &[(T, &str)]) -> io::Result<()> {
        let header = l.header(top);
        self.panel(
            Rect::new(
                header.x - 4,
                header.y,
                header.width + 8,
                header.height + 4 * l.pitch as u32,
            ),
            ICE,
        )?;
        for (i, (_, name)) in actions.iter().enumerate() {
            let r = l.action(top, i, actions.len());
            self.panel(r, ICE)?;
            self.label(inset(r, 2), name, Color::WHITE);
        }
        Ok(())
    }

    fn chest(&mut self, l: &Layout, v: ChestPanelView<'_>) -> io::Result<()> {
        self.storage(l, l.chest_y, &CHEST_ACTIONS)?;
        self.label(l.header(l.chest_y), v.title, GOLD);
        for i in 0..STORAGE {
            let r = l.grid(l.chest_y, i);
            self.card(r, Back::Storage, v.items.get(i).copied().flatten())?;
        }
        Ok(())
    }

    fn shop(&mut self, l: &Layout, v: NpcShopPanelView<'_>) -> io::Result<()> {
        self.storage(l, l.shop_y, &NPC_ACTIONS)?;
        let title = l.header(l.shop_y - l.pitch / 2);
        self.panel(
            Rect {
                height: l.pitch as u32,
                ..title
            },
            GOLD,
        )?;
        self.label(title, v.npc_name, GOLD);
        self.label(l.header(l.shop_y), v.dialogue, Color::WHITE);
        for i in 0..STORAGE {
            let r = l.grid(l.shop_y, i);
            self.background(r, Back::Shop)?;
            if let Some(item) = v.items.get(i) {
                let price = denominations(item.price_copper);
                let n = price.iter().filter(|c| c.1 != 0).count();
                let cols = if n > 2 || (n == 2 && r.width >= 30) {
                    2
                } else {
                    1
                };
                let rows = (n as u32).div_ceil(cols).max(1);
                let line = (r.height / (rows + 1)).min(11);
                let icon = Rect {
                    height: r.height - line * rows,
                    ..r
                };
                self.icon(inset(icon, icon.height / 10), item.item_id)?;
                if !item.affordable {
                    self.image.fill_rect(icon, DIM);
                }
                let badge = Rect::new(r.x, icon.bottom() as i32, r.width, line * rows);
                self.image.fill_rect(badge, Color::rgba(4, 10, 31, 232));
                let color = if item.affordable { Color::WHITE } else { RED };
                if n == 0 {
                    self.label(badge, "Free", color);
                }
                for (j, (id, count)) in price.into_iter().filter(|c| c.1 != 0).enumerate() {
                    let w = r.width / cols;
                    let x = badge.x + (j as u32 % cols * w) as i32;
                    let y = badge.y + (j as u32 / cols * line) as i32;
                    let text = count.to_string();
                    let digits_width = text.len() as u32 * 4 - 1;
                    let coin = line
                        .min(w.saturating_sub(digits_width))
                        .max((w / 5).min(line));
                    self.icon(Rect::new(x, y + ((line - coin) / 2) as i32, coin, coin), id)?;
                    text_in(
                        self.image,
                        self.cache,
                        Rect::new(x + coin as i32, y, w - coin, line),
                        VanillaFont::ItemStack,
                        &text,
                        color,
                        false,
                    );
                }
            }
        }
        Ok(())
    }
}

// Screen-space decals use a single frame, unlike stretchable slot backgrounds.
fn decal(image: &mut RgbaImage, tex: &RgbaImage, r: Rect, frames: u32, tint: Color) {
    let src = Rect::new(0, 0, (tex.width / frames).max(1), tex.height);
    image.blit_sprite_tinted(
        tex,
        src,
        fit(r, src.width, src.height),
        Sprite {
            tint,
            ..Default::default()
        },
    );
}

impl Panels<'_> {
    fn picture(&mut self, r: Rect, path: &str, fallback: &str) -> io::Result<()> {
        if let Some(tex) = optional(self.cache.ui_path(path))? {
            let frames = match path {
                "UI/Bestiary.xnb" | "Lock_1.xnb" if tex.width > tex.height * 3 / 2 => 2,
                _ => 1,
            };
            decal(self.image, tex, r, frames, Color::WHITE);
        } else {
            self.label(r, fallback, ICE);
        }
        Ok(())
    }

    fn quick(&mut self, l: &Layout, v: QuickButtonsView) -> io::Result<()> {
        for (i, action) in quick_actions(v).enumerate() {
            let r = l.grid(l.quick_y, i);
            let (path, alt) = match action {
                QuickButton::Bestiary => ("UI/Bestiary.xnb", "Book"),
                QuickButton::Journey => ("UI/Creative/Journey_Toggle.xnb", "Power"),
                QuickButton::Sort => ("UI/Sort_0.xnb", "Sort"),
                QuickButton::QuickStack => ("UI/ChestStack_0.xnb", "Stack"),
                QuickButton::Trash => ("Trash.xnb", "Trash"),
            };
            if action == QuickButton::Trash {
                self.card(r, Back::Trash, v.trash)?;
                if v.trash.is_some() {
                    continue;
                }
            } else {
                self.background(r, Back::Bag)?;
            }
            self.picture(inset(r, r.width / 7), path, alt)?;
        }
        Ok(())
    }

    fn reforge(&mut self, l: &Layout, v: ReforgePanelView<'_>) -> io::Result<()> {
        self.heading(l.header(l.reforge_y), "Reforge", GOLD);
        self.card(l.grid(l.reforge_y, 0), Back::Gear, v.item)?;
        let hammer = l.hammer();
        self.background(hammer, Back::Highlight)?;
        self.picture(inset(hammer, 2), "Reforge.xnb", "Roll")?;
        let mut line = l.grid(l.reforge_y, 2);
        line.width = 8 * l.pitch as u32;
        line.height /= 2;
        self.left(
            line,
            &format!("Cost: {}", format_coins(v.cost_copper)),
            GOLD,
        );
        line.y += line.height as i32;
        self.left(line, v.prefix_preview, ICE);
        Ok(())
    }

    fn guide(&mut self, l: &Layout, v: GuideCraftView<'_>) -> io::Result<()> {
        self.heading(l.header(l.guide_y), "Crafting • Place a material here", ICE);
        self.card(l.grid(l.guide_y, 0), Back::Highlight, v.sample_item)?;
        for (i, recipe) in v
            .recipes
            .iter()
            .skip(v.scroll_offset)
            .take(COLUMNS - 1)
            .enumerate()
        {
            let r = l.grid(l.guide_y, i + 1);
            self.background(r, Back::Bag)?;
            self.item(r, recipe.output_item, recipe.output_stack, false)?;
        }
        Ok(())
    }

    fn equipment(
        &mut self,
        l: &Layout,
        v: EquipmentPanelView<'_>,
        hover: Option<usize>,
    ) -> io::Result<()> {
        for (i, (tab, name)) in TABS.into_iter().enumerate() {
            let r = l.tab(i);
            let active = tab == v.tab;
            self.background(r, if active { Back::Highlight } else { Back::Bag })?;
            self.label(inset(r, 2), name, if active { GOLD } else { Color::WHITE });
        }
        match v.tab {
            EquipmentTab::Armor => {
                for i in 0..EquipmentPanelState::LOADOUT_COUNT {
                    let r = l.loadout(i);
                    self.background(
                        r,
                        if i == v.loadout_index {
                            Back::Highlight
                        } else {
                            Back::Gear
                        },
                    )?;
                    self.label(r, &(i + 1).to_string(), Color::WHITE);
                }
                let shield = l.loadout(3);
                self.picture(
                    inset(shield, shield.width / 8),
                    "UI/Bestiary/Stat_Defense.xnb",
                    "",
                )?;
                self.label(shield, &v.defense.to_string(), GOLD);
                for row in 0..armor_rows(v) {
                    let accessory = row.checked_sub(ARMOR_SLOTS);
                    let gear = match accessory {
                        None => v.armor.get(row),
                        Some(i) => v.accessories.get(i),
                    };
                    for (column, (back, item)) in [
                        (Back::Dye, v.dye.get(row)),
                        (Back::Vanity, v.vanity.get(row)),
                        (Back::Gear, gear),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.card(l.gear(column, row), back, item.copied().flatten())?;
                    }
                    let r = l.gear(2, row);
                    if hover == Some(TOTAL_INVENTORY_SLOTS + row) {
                        outline(self.image, r, GOLD);
                    }
                    if let Some(i) = accessory {
                        let visible = v.accessory_visible.get(i).copied().unwrap_or(true);
                        let size = (r.width / 3).max(1);
                        let eye = Rect::new(r.right() as i32 - size as i32, r.y, size, size);
                        let (path, alt) = if visible {
                            ("Inventory_Tick_On.xnb", "o")
                        } else {
                            ("Inventory_Tick_Off.xnb", "x")
                        };
                        self.picture(eye, path, alt)?;
                    }
                }
            }
            EquipmentTab::Equipment => {
                for (i, name) in ["Pet", "Light Pet", "Minecart", "Mount", "Hook"]
                    .into_iter()
                    .enumerate()
                {
                    let r = l.gear(2, i);
                    self.card(r, Back::Gear, v.equipment.get(i).copied().flatten())?;
                    self.card(l.gear(1, i), Back::Dye, v.dye.get(i).copied().flatten())?;
                    self.label(
                        Rect {
                            width: 2 * l.pitch as u32,
                            x: l.tab(0).x,
                            ..r
                        },
                        name,
                        ICE,
                    );
                }
            }
            EquipmentTab::Housing => {
                let query = l.loadout(0);
                self.background(
                    query,
                    if v.housing_query_mode {
                        Back::Highlight
                    } else {
                        Back::Bag
                    },
                )?;
                self.label(query, "?", GOLD);
                self.label(
                    Rect {
                        x: l.tab(1).x,
                        width: 3 * l.pitch as u32,
                        ..query
                    },
                    "Housing Query",
                    ICE,
                );
                for (i, &(id, name, housed)) in v.housing_npcs.iter().take(32).enumerate() {
                    let mut r = l.tab(i % 4);
                    r.y += 2 * l.pitch + (i / 4) as i32 * l.pitch * 5 / 4;
                    let tint = if housed { Color::WHITE } else { RED };
                    let banner = if optional(self.cache.ui("House_Banner_0"))?.is_some() {
                        "House_Banner_0"
                    } else {
                        "House_Banner_1"
                    };
                    if let Some(tex) = optional(self.cache.ui(banner))? {
                        decal(self.image, tex, r, 1, tint);
                    } else {
                        self.background(r, Back::Gear)?;
                    }
                    if let Some(tex) = optional(self.cache.npc_head(id))? {
                        decal(self.image, tex, inset(r, r.width / 6), 1, Color::WHITE);
                    } else {
                        self.label(r, &id.to_string(), tint);
                    }
                    self.label(
                        Rect::new(r.x, r.bottom() as i32, r.width, l.pitch as u32 / 4),
                        name,
                        tint,
                    );
                }
            }
            EquipmentTab::Camera => {
                for (i, name) in ["Capture", "Frame", "Settings", "Close"]
                    .into_iter()
                    .enumerate()
                {
                    let r = l.gear(2, i);
                    self.background(r, Back::Bag)?;
                    self.picture(r, &format!("UI/Camera_{i}.xnb"), name)?;
                    self.label(
                        Rect {
                            x: l.tab(0).x,
                            width: 3 * l.pitch as u32,
                            ..r
                        },
                        name,
                        ICE,
                    );
                }
            }
        }
        Ok(())
    }
}

fn duration(ticks: u32) -> String {
    if ticks >= 3600 {
        format!("{}m", ticks / 3600)
    } else {
        format!("{}s", ticks.div_ceil(60))
    }
}

fn fraction(current: u32, maximum: u32) -> f32 {
    current.min(maximum) as f32 / maximum.max(1) as f32
}

struct Resource {
    mana: bool,
    current: u32,
    max: u32,
    count: u32,
    gold: u32,
}

impl Resource {
    fn fill(&self, i: u32) -> f32 {
        (fraction(self.current, self.max) * self.count as f32 - i as f32).clamp(0., 1.)
    }

    fn tint(&self, i: u32) -> Color {
        if self.mana {
            ICE
        } else if i < self.gold {
            GOLD
        } else {
            RED
        }
    }
}

impl Panels<'_> {
    fn resources(&mut self, l: &Layout, hud: HudOverlayView<'_>) -> io::Result<()> {
        let p = (self.image.width / 35).min(l.top as u32 / 5).clamp(1, 24);
        let right = l.width - p as i32 / 2;
        let bars = hud.resource_style == ResourceBarStyle::Bars;
        let life = Resource {
            mana: false,
            current: hud.life,
            max: hud.max_life,
            count: hud.max_life.div_ceil(LIFE_PER_HEART).min(MAX_RED_HEARTS),
            gold: hud.life_fruit.into(),
        };
        let mana = Resource {
            mana: true,
            current: hud.mana,
            max: hud.max_mana,
            count: hud.max_mana.div_ceil(MANA_PER_STAR).min(MAX_MANA_STARS),
            gold: 0,
        };
        for res in [life, mana] {
            let name = if res.mana { "Mana" } else { "Life" };
            let title = format!("{name}: {}/{}", res.current, res.max);
            if bars {
                let y = if res.mana { l.top / 2 } else { 0 };
                self.label(
                    Rect::new(right - (12 * p) as i32, y, 12 * p, p),
                    &title,
                    Color::WHITE,
                );
                self.resource_bar(right, y + p as i32, p, &res)?;
                continue;
            }
            let start = right - (if res.mana { 5 * p } else { 16 * p }) as i32;
            self.label(
                Rect::new(start, 0, if res.mana { 5 * p } else { 10 * p }, p),
                &title,
                Color::WHITE,
            );
            for i in 0..res.count {
                let (x, y) = if res.mana {
                    (right - (2 * p) as i32, (i + 1) * p)
                } else {
                    (start + ((i % 10) * p) as i32, (1 + i / 10) * p)
                };
                self.resource_icon(
                    Rect::new(x, y as i32, p, p),
                    &res,
                    i,
                    hud.resource_style == ResourceBarStyle::Fancy,
                )?;
            }
        }
        Ok(())
    }

    fn resource_icon(&mut self, r: Rect, res: &Resource, i: u32, fancy: bool) -> io::Result<()> {
        let gold = i < res.gold;
        let name = if fancy {
            let frame = if res.mana {
                match (i == 0, i + 1 == res.count) {
                    (true, true) => "Star_Single",
                    (true, false) => "Star_A",
                    (false, true) => "Star_C",
                    _ => "Star_B",
                }
            } else {
                match (i % 10 == 0, i + 1 == res.count || i % 10 == 9) {
                    (true, true) => "Heart_Single_Fancy",
                    (true, false) => "Heart_Left",
                    (false, true) => "Heart_Right",
                    _ => "Heart_Middle",
                }
            };
            let path = format!("UI/PlayerResourceSets/FancyClassic/{frame}.xnb");
            if let Some(tex) = optional(self.cache.ui_path(&path))? {
                blit(self.image, tex, r, Color::WHITE);
            } else {
                outline(self.image, r, GOLD);
            }
            if res.mana {
                "UI/PlayerResourceSets/FancyClassic/Star_Fill.xnb"
            } else if gold {
                "UI/PlayerResourceSets/FancyClassic/Heart_Fill_B.xnb"
            } else {
                "UI/PlayerResourceSets/FancyClassic/Heart_Fill.xnb"
            }
        } else if res.mana {
            "Mana.xnb"
        } else if gold {
            "Heart2.xnb"
        } else {
            "Heart.xnb"
        };
        let fill = res.fill(i);
        let area = inset(
            r,
            if fancy { r.width / 8 } else { r.width / 20 }
                + ((1. - fill) * r.width as f32 / 8.) as u32,
        );
        let a = (56. + 199. * fill).round() as u8;
        if let Some(tex) = optional(self.cache.ui_path(name))? {
            decal(self.image, tex, area, 1, Color { a, ..Color::WHITE });
        } else {
            let color = Color { a, ..res.tint(i) };
            let center = Vec2::new(
                area.x as f32 + area.width as f32 / 2.,
                area.y as f32 + area.height as f32 / 2.,
            );
            circle(self.image, center, area.width as f32 * 0.4, color, color);
        }
        Ok(())
    }

    fn resource_bar(&mut self, right: i32, y: i32, p: u32, res: &Resource) -> io::Result<()> {
        let step = (p / 2).max(1);
        let end = right - (2 * p) as i32;
        let prefix = if res.mana { "MP" } else { "HP" };
        let path = |part: &str| format!("UI/PlayerResourceSets/HorizontalBars/{part}.xnb");
        for (r, part) in [
            (
                Rect::new(end, y - p as i32 / 4, 2 * p, p * 3 / 2),
                format!("{prefix}_Panel_Right"),
            ),
            (
                Rect::new(end - (res.count * step + step / 2) as i32, y, step / 2, p),
                "Panel_Left".into(),
            ),
        ] {
            if let Some(tex) = optional(self.cache.ui_path(&path(&part)))? {
                blit(self.image, tex, r, Color::WHITE);
            }
        }
        let middle = path(&format!("{prefix}_Panel_Middle"));
        for i in 0..res.count {
            let r = Rect::new(end - ((i + 1) * step) as i32, y, step, p);
            if let Some(tex) = optional(self.cache.ui_path(&middle))? {
                blit(self.image, tex, r, Color::WHITE);
            } else {
                self.image.fill_rect(r, NAVY);
                outline(self.image, r, ICE);
            }
            let width = (res.fill(i) * step as f32).round() as u32;
            if width == 0 {
                continue;
            }
            let fill = Rect::new(
                r.right() as i32 - width as i32,
                r.y + p as i32 / 4,
                width,
                step,
            );
            let part = if res.mana {
                "MP_Fill"
            } else if i < res.gold {
                "HP_Fill_Honey"
            } else {
                "HP_Fill"
            };
            if let Some(tex) = optional(self.cache.ui_path(&path(part)))? {
                blit(self.image, tex, fill, Color::WHITE);
            } else {
                self.image.fill_rect(fill, res.tint(i));
            }
        }
        Ok(())
    }

    fn buffs(&mut self, l: &Layout, hud: HudOverlayView<'_>) -> io::Result<()> {
        let w = self.image.width;
        let side = (w / 25).min(l.top as u32 / 3).clamp(1, 32);
        let x = side as i32 / 2;
        let title = Rect::new(
            x + side as i32,
            0,
            (w / 2).saturating_sub(2 * side),
            side * 2 / 3,
        );
        self.label(title, hud.selected_item_name, Color::WHITE);
        if hud.hotbar_locked {
            self.picture(Rect::new(x, 0, side, side), "Lock_1.xnb", "Lock")?;
        }
        let stride = side + side / 5;
        let cols = ((w / 2) / stride).max(1) as usize;
        let y = l.top - (side * 3 / 2) as i32;
        for (i, &(id, ticks)) in hud.buffs.iter().filter(|b| b.1 > 0).enumerate() {
            let r = Rect::new(
                x + (i % cols) as i32 * stride as i32,
                y + (i / cols) as i32 * (side * 3 / 2) as i32,
                side,
                side,
            );
            if r.y >= self.image.height as i32 {
                break;
            }
            if let Some(icon) = optional(self.cache.buff(id))? {
                blit(self.image, icon, r, Color::WHITE);
            } else {
                self.background(r, Back::Gear)?;
                self.label(r, &id.to_string(), ICE);
            }
            self.label(
                Rect::new(r.x, r.bottom() as i32, side, side / 2),
                &duration(ticks),
                Color::WHITE,
            );
        }
        Ok(())
    }

    fn progress(&mut self, r: Rect, value: f32, color: Color) {
        self.image.fill_rect(r, DIM);
        let fill = Rect {
            width: (value.clamp(0., 1.) * r.width as f32).round() as u32,
            ..r
        };
        self.image.fill_rect(fill, color);
        self.image.fill_rect(
            Rect {
                height: fill.height / 4,
                ..fill
            },
            Color::rgba(255, 232, 177, 95),
        );
        outline(self.image, r, GOLD);
    }

    fn bars(&mut self, hud: HudOverlayView<'_>, touch_active: bool) -> io::Result<()> {
        let w = self.image.width;
        let h = (self.image.height / 6).min(76);
        let y = (self.image.height - h) as i32;
        let height = h.saturating_sub(6);
        if let Some(b) = hud.boss_bar {
            let width = if touch_active {
                (w * 2 / 5).min(380)
            } else {
                (w / 2).min(516)
            };
            let r = Rect::new(((w - width) / 2) as i32, y, width, height);
            self.panel(r, GOLD)?;
            let body = inset(r, 6);
            let size = body.height.min(body.width / 4);
            let portrait = Rect {
                width: size,
                ..body
            };
            if let Some(tex) = optional(self.cache.boss_head(b.head_id))? {
                decal(self.image, tex, portrait, 1, Color::WHITE);
            } else {
                self.label(portrait, &b.head_id.to_string(), GOLD);
            }
            let top = Rect::new(
                body.x + size as i32,
                body.y,
                body.width - size,
                body.height / 2,
            );
            self.label(top, b.name, GOLD);
            let bar = Rect {
                y: top.bottom() as i32,
                ..top
            };
            self.progress(
                bar,
                fraction(b.health, b.max_health),
                Color::rgb(179, 26, 53),
            );
            self.label(
                bar,
                &format!("{} / {}", b.health, b.max_health),
                Color::WHITE,
            );
        }
        if let Some(e) = hud.event_bar {
            let width = (w / 4).min(280);
            let r = Rect::new((w - width) as i32, y, width, height);
            self.panel(r, ICE)?;
            let body = inset(r, 6);
            let top = Rect {
                height: body.height * 2 / 5,
                ..body
            };
            self.label(top, e.title, GOLD);
            let mut detail = String::new();
            if let Some(wave) = e.wave {
                detail = format!("Wave {wave}  ");
            }
            if let Some(points) = e.points {
                detail.push_str(&format!("{points} points"));
            }
            let progress = if e.progress.is_nan() {
                0.
            } else {
                e.progress.clamp(0., 1.)
            };
            if detail.is_empty() {
                detail = format!("{:.0}%", progress * 100.);
            }
            self.label(
                Rect {
                    y: top.bottom() as i32,
                    ..top
                },
                &detail,
                Color::WHITE,
            );
            self.progress(
                Rect {
                    y: body.y + 2 * top.height as i32,
                    height: body.height - 2 * top.height,
                    ..body
                },
                progress,
                Color::rgb(64, 166, 136),
            );
        }
        Ok(())
    }

    fn info(
        &mut self,
        l: &Layout,
        ui: &FullUiScene<'_>,
        hud: HudOverlayView<'_>,
    ) -> io::Result<()> {
        let area = sidebar(self.image, l, ui);
        let mut y = ui.minimap.map_or(area.y, |m| {
            map_area(self.image, l, ui, m).bottom() as i32 + 8
        });
        let height = (self.image.height / 23).clamp(1, 24);
        for row in hud.info_rows {
            if y + height as i32 > self.image.height as i32 {
                break;
            }
            let icon = Rect::new(area.x, y, height, height);
            self.picture(
                inset(icon, 2),
                &format!("UI/InfoIcon_{}.xnb", row.icon_id),
                "•",
            )?;
            self.left(
                Rect::new(
                    icon.right() as i32,
                    y,
                    area.width.saturating_sub(height),
                    height,
                ),
                &format!("{} {}", row.label, row.value),
                Color::WHITE,
            );
            y += height as i32;
        }
        Ok(())
    }
}

fn denominations(price: u64) -> [(u16, u64); 4] {
    [
        (74, price / 1_000_000),
        (73, price / 10_000 % 100),
        (72, price / 100 % 100),
        (71, price % 100),
    ]
}

// Use the same inclusive radius test as ButtonConfig::contains.
fn circle(image: &mut RgbaImage, center: Vec2, radius: f32, fill: Color, rim: Color) {
    let left = ((center.x - radius).ceil() as i32).max(0);
    let top = ((center.y - radius).ceil() as i32).max(0);
    let right = ((center.x + radius).floor() as i32).min(image.width as i32 - 1);
    let bottom = ((center.y + radius).floor() as i32).min(image.height as i32 - 1);
    let inner = (radius - (radius / 32.).clamp(1., 3.)).max(0.);
    for y in top..=bottom {
        for x in left..=right {
            let distance = (Vec2::new(x as f32, y as f32) - center).length_squared();
            if distance <= radius * radius {
                image.blend_pixel(x, y, if distance > inner * inner { rim } else { fill });
            }
        }
    }
}

fn action_label(action: ButtonAction) -> &'static str {
    match action {
        ButtonAction::Jump => "Jump",
        ButtonAction::Grapple => "Grapple",
        ButtonAction::QuickHeal => "Heal",
        ButtonAction::QuickMana => "Mana",
        ButtonAction::QuickBuff => "Buff",
        ButtonAction::Mount => "Mount",
        ButtonAction::Interact => "Use",
        ButtonAction::SmartCursor => "Smart",
        ButtonAction::Inventory => "Inv",
        ButtonAction::Map => "Map",
        ButtonAction::ZoomIn => "+",
        ButtonAction::ZoomOut => "-",
    }
}

fn touch(image: &mut RgbaImage, cache: &mut TextureCache, controls: &ControlLayout) {
    let opacity = if controls.opacity.is_finite() {
        controls.opacity.clamp(0., 1.)
    } else {
        DEFAULT_LAYOUT_OPACITY
    };
    if opacity == 0. {
        return;
    }
    let fade = |c: Color, a: u8| Color {
        a: (opacity * a as f32).round() as u8,
        ..c
    };
    for (mut stick, accent) in [(controls.move_stick, ICE), (controls.aim_stick, GOLD)] {
        stick.sanitize();
        circle(
            image,
            stick.center,
            stick.radius,
            fade(NAVY, 98),
            fade(accent, 191),
        );
        circle(
            image,
            stick.center,
            stick.radius * 0.36,
            fade(accent, 140),
            fade(Color::WHITE, 232),
        );
    }
    for mut b in controls.buttons.iter().copied() {
        b.sanitize();
        circle(image, b.center, b.radius, fade(NAVY, 174), fade(ICE, 210));
        if b.center.x.abs() > image.width as f32 + b.radius
            || b.center.y.abs() > image.height as f32 + b.radius
        {
            continue;
        }
        let half = (b.radius - 1.).floor() as i32;
        let r = Rect::new(
            b.center.x.round() as i32 - half,
            b.center.y.round() as i32 - half / 2,
            (2 * half + 1) as u32,
            (half + 1) as u32,
        );
        let text = action_label(b.action);
        let text = if text.len() * 6 - 1 > r.width as usize {
            &text[..1]
        } else {
            text
        };
        // Compensate for the dark outline under translucent glyphs.
        let ink = Color {
            a: (opacity.sqrt() * 255.).round() as u8,
            ..Color::WHITE
        };
        label(image, cache, r, text, ink);
    }
}

fn sidebar(image: &RgbaImage, l: &Layout, ui: &FullUiScene<'_>) -> Rect {
    let (w, h) = (image.width, image.height);
    let p = l.pitch as u32;
    let inventory = ui.inventory.is_some_and(|v| v.open);
    let left = if ui.chest.is_some_and(|v| v.open) || ui.shop.is_some_and(|v| v.open) {
        13 * p + p / 2
    } else if inventory {
        12 * p + p / 2
    } else if ui.crafting.is_some_and(|v| v.open)
        || ui.guide_craft.is_some()
        || ui.reforge.is_some()
    {
        10 * p + p / 2
    } else {
        0
    };
    let gear = if ui.equipment.is_some() {
        4 * p
    } else if inventory {
        p + p / 2
    } else {
        0
    };
    let mana = if ui
        .hud
        .is_some_and(|v| v.resource_style != ResourceBarStyle::Bars)
    {
        (w / 35).min(24) * 3
    } else {
        0
    };
    let right = w.saturating_sub(gear.max(mana));
    let width = right.saturating_sub(left).min(w / 3).min(252);
    let height = (h / 3).min(180);
    let top = if ui.hud.is_some() {
        l.top
    } else if left > 0 {
        0
    } else {
        (h / 8).min(92) as i32
    };
    inset(
        Rect::new((right - width) as i32, top, width, height),
        (width.min(height) / 6).min(12),
    )
}

fn map_area(image: &RgbaImage, l: &Layout, ui: &FullUiScene<'_>, map: MinimapView<'_>) -> Rect {
    let (w, h) = (image.width, image.height);
    if map.fullscreen {
        return fit(
            inset(image.bounds(), (w.min(h) / 16).min(40)),
            map.width,
            map.height,
        );
    }
    let area = sidebar(image, l, ui);
    if area.is_empty() {
        return area;
    }
    let r = fit(area, map.width, map.height);
    Rect::new(
        area.right() as i32 - r.width as i32,
        area.y,
        r.width,
        r.height,
    )
}

fn minimap(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    l: &Layout,
    ui: &FullUiScene<'_>,
    map: MinimapView<'_>,
) -> io::Result<()> {
    let len = (map.width as usize)
        .checked_mul(map.height as usize)
        .and_then(|n| n.checked_mul(4));
    if len != Some(map.rgba.len()) || len == Some(0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid minimap RGBA dimensions",
        ));
    }
    if map.fullscreen {
        image.fill_rect(image.bounds(), DIM);
    }
    let r = map_area(image, l, ui, map);
    if r.is_empty() {
        return Ok(());
    }
    let frame = Rect::new(r.x - 4, r.y - 4, r.width + 8, r.height + 8);
    image.fill_rect(frame, NAVY);
    outline(image, frame, Color::rgb(115, 69, 27));
    outline(image, inset(frame, 1), GOLD);
    outline(image, inset(frame, 2), Color::rgb(191, 122, 49));
    // Borrow the source pixels directly; no full-world texture copy per frame.
    for y in 0..r.height {
        let sy = u64::from(y) * u64::from(map.height) / u64::from(r.height);
        for x in 0..r.width {
            let sx = u64::from(x) * u64::from(map.width) / u64::from(r.width);
            let i = (sy * map.width as u64 + sx) as usize * 4;
            let px = &map.rgba[i..i + 4];
            image.blend_pixel(
                r.x + x as i32,
                r.y + y as i32,
                Color::rgba(px[0], px[1], px[2], px[3]),
            );
        }
    }
    for x in [r.x - 2, r.right() as i32 + 1] {
        for y in [r.y - 2, r.bottom() as i32 + 1] {
            let corner = Rect::new(x - 3, y - 3, 7, 7);
            image.fill_rect(corner, GOLD);
            outline(image, corner, Color::rgb(103, 63, 23));
            image.fill_rect(inset(corner, 2), Color::rgb(39, 172, 198));
        }
    }
    let position = |norm: Vec2| {
        Vec2::new(
            r.x as f32 + (norm.x.clamp(0., 1.) * (r.width - 1) as f32).round(),
            r.y as f32 + (norm.y.clamp(0., 1.) * (r.height - 1) as f32).round(),
        )
    };
    if map.fullscreen {
        let mut panels = Panels { image, cache };
        for pin in ui.map_pins {
            if !pin.position.x.is_finite() || !pin.position.y.is_finite() {
                continue;
            }
            let c = position(pin.position);
            let dst = Rect::new(c.x as i32 - 12, c.y as i32 - 12, 24, 24);
            match pin.kind {
                MapPinKind::Spawn => panels.picture(dst, "UI/SpawnPoint.xnb", "S")?,
                MapPinKind::Bed => panels.picture(dst, "UI/SpawnBed.xnb", "B")?,
                MapPinKind::Death => panels.picture(dst, "MapDeath.xnb", "X")?,
                MapPinKind::Npc(id) => {
                    if let Some(tex) = optional(panels.cache.npc_head(id))? {
                        decal(panels.image, tex, dst, 1, Color::WHITE);
                    } else {
                        panels.label(dst, &id.to_string(), GOLD);
                    }
                }
                MapPinKind::Pylon(id) => panels.icon(dst, id)?,
            }
            let width = panels.image.width.min(144);
            let x = (c.x as i32 - width as i32 / 2).clamp(0, (panels.image.width - width) as i32);
            let y = if dst.bottom() + 20 > panels.image.height as i64 {
                dst.y - 20
            } else {
                dst.bottom() as i32
            };
            panels.label(Rect::new(x, y, width, 20), pin.label, Color::WHITE);
        }
    }
    if map.player_norm.x.is_finite() && map.player_norm.y.is_finite() {
        let center = position(map.player_norm);
        circle(image, center, 4., Color::BLACK, Color::WHITE);
        circle(image, center, 2., GOLD, GOLD);
    }
    Ok(())
}

impl Panels<'_> {
    fn chat(&mut self, v: ChatBoxView<'_>, bottom: i32) -> io::Result<()> {
        let width = self.image.width.saturating_sub(16).min(640);
        let mut y = bottom - 8;
        if v.open {
            y -= 34;
            let r = Rect::new(8, y, width, 34);
            self.panel(r, ICE)?;
            self.left(inset(r, 5), &format!("> {}|", v.input), Color::WHITE);
        }
        for line in v
            .lines
            .iter()
            .rev()
            .filter(|line| v.open || line.ttl_ticks > 0)
            .take(10)
        {
            let parts = self.cache.font_cache().wrap_text(
                VanillaFont::MouseText,
                &line.text,
                1.,
                width as f32,
            );
            for part in parts.iter().rev() {
                y -= 24;
                if y < 0 {
                    return Ok(());
                }
                self.left(Rect::new(8, y, width, 24), part, line.color);
            }
        }
        Ok(())
    }

    fn death(&mut self, v: DeathOverlayView<'_>) {
        let (w, h) = (self.image.width, self.image.height);
        self.image
            .fill_rect(self.image.bounds(), Color::rgba(54, 3, 16, 155));
        let unit = (h / 8).min(52);
        let row = |i: i32, n: u32| {
            Rect::new(
                (w / 20) as i32,
                h as i32 / 2 + i * unit as i32,
                w - w / 10,
                n * unit,
            )
        };
        let title = if v.message.is_empty() {
            "You were slain..."
        } else {
            v.message
        };
        text_in(
            self.image,
            self.cache,
            row(-2, 2),
            VanillaFont::DeathText,
            title,
            Color::rgb(255, 70, 70),
            false,
        );
        if v.coins_dropped_copper > 0 {
            self.label(
                row(0, 1),
                &format!("Dropped {}", format_coins(v.coins_dropped_copper)),
                GOLD,
            );
        }
        self.label(
            row(1, 1),
            &format!("Respawn in {}s", v.respawn_seconds),
            Color::WHITE,
        );
    }

    fn tooltip(&mut self, card: &TooltipCard, cursor: Vec2) -> io::Result<()> {
        let (w, h) = (self.image.width, self.image.height);
        let pad = 10.min(w.min(h) / 5);
        let limit = (w - 2 * pad).clamp(1, 480);
        let fonts = self.cache.font_cache();
        let font = VanillaFont::MouseText;
        let row = fonts.measure_text(font, "Mg", 1.).1.ceil().max(18.) as u32 + 2;
        let mut lines = Vec::new();
        let mut width = 0;
        for line in &card.lines {
            let color = if line.is_title {
                card.border_color
            } else {
                line.color
            };
            for part in fonts.wrap_text(font, &line.text, 1., limit as f32) {
                width = width.max(fonts.measure_text(font, &part, 1.).0.ceil() as u32);
                lines.push((part, color));
            }
        }
        if lines.is_empty() {
            return Ok(());
        }
        let row = row.min((h - 2 * pad) / lines.len() as u32);
        let width = width.min(limit) + 2 * pad;
        let height = row * lines.len() as u32 + 2 * pad;
        let anchor = |coord: f32, total: u32, size: u32| {
            let pos = (coord as i32).clamp(0, total as i32);
            let end = total.saturating_sub(size) as i32;
            if pos.saturating_add(18) <= end {
                pos + 18
            } else {
                (pos - size as i32 - 8).clamp(0, end)
            }
        };
        let x = anchor(cursor.x, w, width);
        let y = anchor(cursor.y, h, height);
        self.panel(Rect::new(x, y, width, height), card.border_color)?;
        for (i, (part, color)) in lines.iter().enumerate() {
            let r = Rect::new(
                x + pad as i32,
                y + (pad + i as u32 * row) as i32,
                width - 2 * pad,
                row,
            );
            self.left(r, part, *color);
        }
        Ok(())
    }
}

/// Composite onto the existing frame. Missing optional images get local
/// placeholders, while malformed content and other I/O failures are reported.
pub fn render_full_ui(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    ui: &FullUiScene<'_>,
) -> io::Result<()> {
    if image.bounds().is_empty() {
        return Ok(());
    }
    let l = Layout::new(image.width, image.height, ui);
    let mut panels = Panels { image, cache };
    let inventory = ui.inventory.filter(|v| v.open);
    if let Some(v) = inventory {
        panels.inventory(&l, v, ui.equipment.is_some())?;
    }
    if let Some(v) = ui.chest.filter(|v| v.open) {
        panels.chest(&l, v)?;
    }
    if let Some(v) = ui.shop.filter(|v| v.open) {
        panels.shop(&l, v)?;
    }
    if let Some(v) = ui.crafting.filter(|v| v.open) {
        panels.crafting(&l, v)?;
    }
    if let Some(map) = ui.minimap.filter(|map| !map.fullscreen) {
        minimap(panels.image, panels.cache, &l, ui, map)?;
    }
    if let Some(v) = ui.quick_buttons {
        panels.quick(&l, v)?;
    }
    if let Some(v) = ui.equipment {
        panels.equipment(&l, v, inventory.and_then(|i| i.hovered_slot))?;
    }
    if let Some(v) = ui.reforge {
        panels.reforge(&l, v)?;
    }
    if let Some(v) = ui.guide_craft {
        panels.guide(&l, v)?;
    }
    if let Some(v) = ui.hud {
        panels.resources(&l, v)?;
        panels.buffs(&l, v)?;
        panels.info(&l, ui, v)?;
        panels.bars(v, ui.touch_layout.is_some())?;
    }
    if let Some(v) = inventory {
        let pos = v.cursor_screen;
        let p = l.pitch as f32;
        if pos.x >= -p
            && pos.y >= -p
            && pos.x < panels.image.width as f32 + p
            && pos.y < panels.image.height as f32 + p
        {
            let mut r = l.cell(pos.x.round() as i32, pos.y.round() as i32);
            r.x -= r.width as i32 / 2;
            r.y -= r.height as i32 / 2;
            panels.stack(r, v.cursor_item)?;
        }
    }
    if let Some(map) = ui.minimap.filter(|map| map.fullscreen) {
        minimap(panels.image, panels.cache, &l, ui, map)?;
    } else if let Some(card) = ui.tooltip {
        let center = Vec2::new(
            panels.image.width as f32 / 2.,
            panels.image.height as f32 / 2.,
        );
        panels.tooltip(card, ui.inventory.map_or(center, |v| v.cursor_screen))?;
    }
    if let Some(controls) = ui.touch_layout {
        touch(panels.image, panels.cache, controls);
    }
    if let Some(v) = ui.chat {
        let h = panels.image.height;
        let reserve = if ui.hud.is_some_and(|v| v.boss_bar.is_some()) {
            (h / 6).min(76)
        } else {
            0
        };
        panels.chat(v, (h - reserve) as i32)?;
    }
    if let Some(v) = ui.death {
        panels.death(v);
    }
    if let Some(v) = ui.menu {
        menu(panels.image, panels.cache, v);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::ItemId;

    fn draw(w: u32, h: u32, ui: &FullUiScene<'_>) -> RgbaImage {
        let mut image = RgbaImage::new(w, h);
        render_full_ui(
            &mut image,
            &mut TextureCache::new("missing-ui-test-content"),
            ui,
        )
        .unwrap();
        image
    }

    fn pixel(image: &RgbaImage, x: i32, y: i32) -> Color {
        assert!(image.bounds().contains(IVec2::new(x, y)));
        let i = (y as usize * image.width as usize + x as usize) * 4;
        Color::rgba(
            image.pixels[i],
            image.pixels[i + 1],
            image.pixels[i + 2],
            image.pixels[i + 3],
        )
    }

    fn has(image: &RgbaImage, r: Rect, color: Color) -> bool {
        assert_eq!(image.bounds().intersection(r), Some(r));
        (r.y..r.bottom() as i32)
            .any(|y| (r.x..r.right() as i32).any(|x| pixel(image, x, y) == color))
    }

    fn stack() -> ItemStack {
        ItemStack::new(ItemId::new(5).unwrap(), 42, 999)
    }

    fn bag(inv: &PlayerInventory) -> FullUiScene<'_> {
        FullUiScene {
            inventory: Some(InventoryView {
                inventory: inv,
                cursor_item: None,
                cursor_screen: Vec2::ZERO,
                hovered_slot: None,
                open: true,
            }),
            ..Default::default()
        }
    }

    fn center(r: Rect) -> Vec2 {
        Vec2::new(
            r.x as f32 + r.width as f32 / 2.,
            r.y as f32 + r.height as f32 / 2.,
        )
    }

    fn hud() -> HudOverlayView<'static> {
        HudOverlayView {
            life: 365,
            max_life: 410,
            life_fruit: 2,
            mana: 113,
            max_mana: 200,
            selected_item_name: "Test item",
            hotbar_locked: true,
            buffs: &[(1, 14400), (2, 1680), (3, 0)],
            boss_bar: Some(BossBarView {
                name: "Boss",
                head_id: 0,
                health: 500,
                max_health: 1000,
            }),
            event_bar: Some(EventBarView {
                title: "Raid",
                progress: 0.6,
                wave: Some(2),
                points: Some(82),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn resources_timers_bars_and_info_follow_view_data() {
        assert_eq!(duration(14400), "4m");
        assert_eq!(duration(1680), "28s");
        assert_eq!(duration(1), "1s");
        let rows = [InfoAccessoryRow {
            icon_id: 1,
            label: "Depth".into(),
            value: "50".into(),
        }];
        let mut ui = FullUiScene {
            hud: Some(HudOverlayView {
                info_rows: &rows,
                ..hud()
            }),
            minimap: Some(MinimapView {
                width: 1,
                height: 1,
                rgba: &[10, 20, 30, 255],
                player_norm: Vec2::ZERO,
                fullscreen: false,
            }),
            ..Default::default()
        };
        let (w, h) = (1000, 720);
        let classic = draw(w, h, &ui);
        assert!(has(&classic, Rect::new(595, 24, 255, 48), GOLD));
        assert!(has(&classic, Rect::new(595, 24, 255, 48), RED));
        assert!(has(&classic, Rect::new(930, 24, 70, 240), ICE));
        assert!(has(&classic, Rect::new(0, 76, 100, 48), Color::WHITE));
        assert!(has(
            &classic,
            Rect::new(250, 644, 500, 70),
            Color::rgb(179, 26, 53)
        ));
        assert!(has(
            &classic,
            Rect::new(750, 644, 250, 70),
            Color::rgb(64, 166, 136)
        ));
        let map = map_area(&classic, &Layout::new(w, h, &ui), &ui, ui.minimap.unwrap());
        assert!(has(
            &classic,
            Rect::new(670, map.bottom() as i32 + 8, 300, 24),
            Color::WHITE
        ));
        ui.hud.as_mut().unwrap().resource_style = ResourceBarStyle::Fancy;
        let fancy = draw(w, h, &ui);
        ui.hud.as_mut().unwrap().resource_style = ResourceBarStyle::Bars;
        let bars = draw(w, h, &ui);
        assert_ne!(classic, fancy);
        assert_ne!(bars, fancy);
        assert!(has(&bars, Rect::new(690, 24, 270, 24), GOLD));
    }

    #[test]
    fn panel_controls_share_painted_rectangles_and_modal_rules() {
        let inv = PlayerInventory::new();
        let gear = [Some(stack()); 7];
        let mut ui = FullUiScene {
            equipment: Some(EquipmentPanelView {
                armor: &gear,
                vanity: &gear,
                dye: &gear,
                accessories: &gear,
                accessory_visible: &[true, false],
                loadout_index: 2,
                defense: 41,
                ..Default::default()
            }),
            reforge: Some(ReforgePanelView {
                item: Some(stack()),
                cost_copper: 10203,
                prefix_preview: "Fast",
            }),
            quick_buttons: Some(QuickButtonsView {
                journey: true,
                trash: Some(stack()),
            }),
            chest: Some(ChestPanelView {
                title: "Storage",
                items: &[],
                open: true,
            }),
            shop: Some(NpcShopPanelView {
                npc_name: "A",
                dialogue: "Hello",
                items: &[],
                open: true,
            }),
            ..bag(&inv)
        };
        for (w, h) in [(1280, 900), (800, 480), (320, 240)] {
            let l = Layout::new(w, h, &ui);
            let image = draw(w, h, &ui);
            let painted = |r: Rect| {
                assert_eq!(image.bounds().intersection(r), Some(r));
                let p = center(r);
                assert_ne!(pixel(&image, p.x as i32, p.y as i32).a, 0);
                p
            };
            for (i, (tab, _)) in TABS.into_iter().enumerate() {
                assert_eq!(
                    hit_test_equipment_tab(w, h, &ui, painted(l.tab(i))),
                    Some(tab)
                );
            }
            for i in 0..3 {
                let r = l.loadout(i);
                assert_eq!(hit_test_loadout_tab(w, h, &ui, painted(r)), Some(i));
                assert_eq!(
                    hit_test_loadout_tab(w, h, &ui, Vec2::new(r.right() as f32, r.y as f32)),
                    None
                );
            }
            for i in 0..10 {
                assert_eq!(
                    hit_test_inventory_slot(w, h, &ui, painted(l.gear(2, i))),
                    Some(58 + i)
                );
                assert_eq!(
                    hit_test_inventory_slot(w, h, &ui, painted(l.gear(1, i))),
                    None
                );
            }
            for (i, b) in quick_actions(ui.quick_buttons.unwrap()).enumerate() {
                assert_eq!(
                    hit_test_quick_button(w, h, &ui, painted(l.grid(l.quick_y, i))),
                    Some(b)
                );
            }
            for (i, (action, _)) in CHEST_ACTIONS.into_iter().enumerate() {
                let pos = painted(l.action(l.chest_y, i, CHEST_ACTIONS.len()));
                assert_eq!(hit_test_chest_action(w, h, &ui, pos), Some(action));
                assert_eq!(hit_test_chest_slot(w, h, &ui, pos), None);
            }
            for (i, (action, _)) in NPC_ACTIONS.into_iter().enumerate() {
                let pos = painted(l.action(l.shop_y, i, NPC_ACTIONS.len()));
                assert_eq!(hit_test_npc_action(w, h, &ui, pos), Some(action));
            }
            assert!(hit_test_reforge_button(w, h, &ui, painted(l.hammer())));
            assert!(!hit_test_reforge_button(
                w,
                h,
                &ui,
                painted(l.grid(l.reforge_y, 0))
            ));
            let mut blocked = ui;
            blocked.death = Some(DeathOverlayView::default());
            assert!(!hit_test_reforge_button(w, h, &blocked, center(l.hammer())));
            blocked.death = None;
            blocked.chat = Some(ChatBoxView {
                open: true,
                ..Default::default()
            });
            assert_eq!(
                hit_test_equipment_tab(w, h, &blocked, center(l.tab(0))),
                None
            );
        }
        ui.equipment.as_mut().unwrap().tab = EquipmentTab::Housing;
        ui.quick_buttons.as_mut().unwrap().journey = false;
        let l = Layout::new(800, 480, &ui);
        assert_eq!(
            hit_test_loadout_tab(800, 480, &ui, center(l.loadout(0))),
            None
        );
        assert_eq!(
            hit_test_quick_button(800, 480, &ui, center(l.grid(l.quick_y, 1))),
            Some(QuickButton::Sort)
        );
    }

    #[test]
    fn full_map_pins_follow_normalized_texels_only_in_fullscreen() {
        let map = MinimapView {
            width: 1,
            height: 1,
            rgba: &[21, 19, 17, 255],
            player_norm: Vec2::ZERO,
            fullscreen: true,
        };
        let kinds = [
            MapPinKind::Npc(1),
            MapPinKind::Spawn,
            MapPinKind::Bed,
            MapPinKind::Death,
            MapPinKind::Pylon(5),
        ];
        let pins: Vec<_> = kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| MapPinView {
                kind,
                position: Vec2::new((i as f32 + 1.) / 6., 0.5),
                label: "Marker",
            })
            .collect();
        for fullscreen in [false, true] {
            let ui = FullUiScene {
                minimap: Some(MinimapView { fullscreen, ..map }),
                ..Default::default()
            };
            let baseline = draw(600, 480, &ui);
            let marked = draw(
                600,
                480,
                &FullUiScene {
                    map_pins: &pins,
                    ..ui
                },
            );
            if fullscreen {
                for i in 1..=5 {
                    assert!(has(
                        &marked,
                        Rect::new(90 + i * 70 - 25, 250, 50, 24),
                        Color::WHITE
                    ));
                }
            } else {
                assert_eq!(baseline, marked);
            }
        }
    }

    #[test]
    fn tooltip_wraps_at_edges_chat_expires_and_death_counts_down() {
        use tr_ui::tooltip::TooltipLine;
        let card = TooltipCard {
            border_color: GOLD,
            lines: vec![
                TooltipLine {
                    text: "Title".into(),
                    color: GOLD,
                    is_title: true,
                },
                TooltipLine {
                    text: "Long colored text that wraps across multiple lines".into(),
                    color: ICE,
                    is_title: false,
                },
            ],
        };
        let inv = PlayerInventory::new();
        let mut ui = bag(&inv);
        ui.inventory.as_mut().unwrap().open = false;
        ui.tooltip = Some(&card);
        for pos in [
            Vec2::ZERO,
            Vec2::new(199., 149.),
            Vec2::new(f32::NAN, f32::INFINITY),
        ] {
            ui.inventory.as_mut().unwrap().cursor_screen = pos;
            let image = draw(200, 150, &ui);
            assert!(has(&image, image.bounds(), GOLD));
            assert!(has(&image, image.bounds(), ICE));
            assert!(has(&image, image.bounds(), Color::BLACK));
        }
        let lines = [
            ChatLine {
                text: "expired".into(),
                color: RED,
                ttl_ticks: 0,
            },
            ChatLine {
                text: "recent".into(),
                color: ICE,
                ttl_ticks: 60,
            },
        ];
        ui.tooltip = None;
        ui.chat = Some(ChatBoxView {
            lines: &lines,
            input: "hello",
            open: false,
        });
        let closed = draw(400, 240, &ui);
        assert!(!has(&closed, closed.bounds(), RED));
        assert!(has(&closed, closed.bounds(), ICE));
        ui.chat.as_mut().unwrap().open = true;
        let open = draw(400, 240, &ui);
        assert!(has(&open, open.bounds(), RED));
        assert!(has(&open, open.bounds(), Color::WHITE));
        ui.death = Some(DeathOverlayView {
            coins_dropped_copper: 100,
            respawn_seconds: 10,
            ..Default::default()
        });
        let dead = draw(400, 240, &ui);
        assert!(has(&dead, dead.bounds(), Color::rgb(255, 70, 70)));
        assert!(has(&dead, dead.bounds(), GOLD));
        ui.death.as_mut().unwrap().respawn_seconds = 9;
        assert_ne!(dead, draw(400, 240, &ui));
    }

    #[test]
    fn all_overlay_views_clip_on_tiny_surfaces() {
        let mut favorite = stack();
        favorite.favorited = true;
        let recipes = [CraftingEntryView {
            recipe_index: 0,
            output_item: 5,
            output_stack: 2,
            ingredients: vec![],
            can_craft: true,
        }];
        let mut ui = FullUiScene {
            hud: Some(HudOverlayView {
                max_life: 0,
                max_mana: u32::MAX,
                event_bar: Some(EventBarView {
                    progress: f32::NAN,
                    ..Default::default()
                }),
                ..hud()
            }),
            equipment: Some(EquipmentPanelView {
                armor: &[Some(favorite)],
                housing_query_mode: true,
                housing_npcs: &[(1, "Guide", true), (2, "Vendor", false)],
                ..Default::default()
            }),
            reforge: Some(ReforgePanelView::default()),
            guide_craft: Some(GuideCraftView {
                sample_item: Some(stack()),
                recipes: &recipes,
                scroll_offset: 0,
            }),
            quick_buttons: Some(QuickButtonsView::default()),
            chat: Some(ChatBoxView {
                open: true,
                input: "abc",
                lines: &[],
            }),
            death: Some(DeathOverlayView::default()),
            ..Default::default()
        };
        for (tab, _) in TABS {
            ui.equipment.as_mut().unwrap().tab = tab;
            for style in [
                ResourceBarStyle::Classic,
                ResourceBarStyle::Fancy,
                ResourceBarStyle::Bars,
            ] {
                ui.hud.as_mut().unwrap().resource_style = style;
                for (w, h) in [(0, 0), (1, 1), (5, 3), (19, 83), (360, 240)] {
                    let image = draw(w, h, &ui);
                    assert_eq!(image.pixels.len(), (w * h * 4) as usize);
                }
            }
        }
        ui.death = None;
        ui.chat = None;
        let image = draw(800, 480, &ui);
        let l = Layout::new(800, 480, &ui);
        assert!(has(&image, l.grid(l.guide_y, 1), Color::WHITE));
    }

    #[test]
    fn all_inventory_boxes_match_inclusive_and_exclusive_edges() {
        let inv = PlayerInventory::new();
        let ui = bag(&inv);
        for (w, h) in [(1280, 720), (801, 481), (320, 240), (361, 720)] {
            let layout = Layout::new(w, h, &ui);
            let image = draw(w, h, &ui);
            let hit = |p| hit_test_inventory_slot(w, h, &ui, p);
            for i in 0..66 {
                let r = layout.inventory(i);
                assert_eq!(hit(center(r)), Some(i));
                for (x, y) in [(r.x, r.y), (r.right() as i32 - 1, r.bottom() as i32 - 1)] {
                    assert_ne!(pixel(&image, x, y).a, 0);
                    assert_eq!(hit(Vec2::new(x as f32 + 0.75, y as f32 + 0.75)), Some(i));
                }
                let gap = r.right() as i32;
                assert_eq!(hit(Vec2::new(gap as f32, r.y as f32)), None);
                assert_eq!(pixel(&image, gap, r.y).a, 0, "{w}x{h}, index {i}");
            }
            for p in [
                Vec2::new(-0.5, 0.),
                Vec2::new(f32::NAN, 0.),
                Vec2::new(w as f32, h as f32),
            ] {
                assert_eq!(hit(p), None);
            }
        }
    }

    #[test]
    fn equipment_counts_hover_drag_and_closed_state() {
        let mut inv = PlayerInventory::new();
        inv.armor[2] = Some(stack());
        inv.accessories[4] = Some(stack());
        let mut ui = bag(&inv);
        let view = ui.inventory.as_mut().unwrap();
        view.cursor_item = Some(stack());
        view.cursor_screen = Vec2::new(650., 400.);
        view.hovered_slot = Some(56);
        let image = draw(800, 480, &ui);
        let layout = Layout::new(800, 480, &ui);
        for r in [
            layout.inventory(60),
            layout.inventory(65),
            Rect::new(624, 374, 52, 52),
        ] {
            assert!(has(&image, r, Color::BLACK));
            assert!(has(&image, r, Color::WHITE));
        }
        let r = layout.inventory(56);
        assert_eq!(pixel(&image, r.x, r.y), GOLD);
        ui.inventory.as_mut().unwrap().open = false;
        assert_eq!(draw(800, 480, &ui), RgbaImage::new(800, 480));
        assert_eq!(hit_test_inventory_slot(800, 480, &ui, center(r)), None);
    }

    #[test]
    fn craft_scroll_selection_and_ingredients_have_distinct_targets() {
        let entries = vec![
            CraftingEntryView {
                recipe_index: 88,
                output_item: 5,
                output_stack: 3,
                ingredients: vec![(1, 1), (2, 12)],
                can_craft: false
            };
            13
        ];
        let mut ui = FullUiScene {
            crafting: Some(CraftingPanelView {
                entries: &entries,
                selected: 5,
                scroll_offset: 4,
                open: true,
            }),
            ..Default::default()
        };
        let (w, h) = (800, 480);
        let layout = Layout::new(w, h, &ui);
        let image = draw(w, h, &ui);
        let hit = |r| hit_test_crafting_slot(w, h, &ui, center(r));
        let r = layout.grid(layout.craft_y, 1);
        assert_eq!(hit(r), Some(5));
        assert_eq!(pixel(&image, r.x, r.y), GOLD);
        assert_eq!(hit(layout.grid(layout.craft_y, 8)), Some(12));
        assert_eq!(hit(layout.grid(layout.craft_y, 9)), None);
        for i in 0..2 {
            let r = layout.grid(layout.craft_y + layout.pitch, i);
            assert!(has(&image, r, Color::BLACK));
            assert_eq!(hit(r), None);
        }
        ui.crafting.as_mut().unwrap().scroll_offset = usize::MAX;
        assert_eq!(hit_test_crafting_slot(w, h, &ui, center(r)), None);
        assert_eq!(pixel(&draw(w, h, &ui), r.x, r.y).a, 0);
    }

    #[test]
    fn chest_and_shop_preserve_all_rows_and_split_prices() {
        assert_eq!(
            denominations(2_030_405),
            [(74, 2), (73, 3), (72, 4), (71, 5)]
        );
        let inv = PlayerInventory::new();
        let mut items = [None; 40];
        items[39] = Some(stack());
        let offers = [ShopItemView {
            item_id: 5,
            price_copper: 2_030_405,
            affordable: false,
        }];
        let ui = FullUiScene {
            chest: Some(ChestPanelView {
                title: "Storage",
                items: &items,
                open: true,
            }),
            shop: Some(NpcShopPanelView {
                npc_name: "Merchant",
                dialogue: "Hello!",
                items: &offers,
                open: true,
            }),
            ..bag(&inv)
        };
        let (w, h) = (1024, 900);
        let l = Layout::new(w, h, &ui);
        let image = draw(w, h, &ui);
        assert!(l.inventory(49).bottom() <= i64::from(l.chest_y));
        assert!(l.grid(l.chest_y, 39).bottom() <= i64::from(l.shop_y));
        for i in 0..40 {
            let r = l.grid(l.chest_y, i);
            assert_eq!(hit_test_chest_slot(w, h, &ui, center(r)), Some(i));
            assert_ne!(pixel(&image, r.x, r.y).a, 0);
            let shop = l.grid(l.shop_y, i);
            assert_ne!(
                pixel(&image, shop.right() as i32 - 1, shop.bottom() as i32 - 1).a,
                0
            );
            assert_eq!(
                hit_test_shop_slot(w, h, &ui, center(shop)),
                (i == 0).then_some(0)
            );
            assert_eq!(hit_test_chest_slot(w, h, &ui, center(shop)), None);
        }
        assert!(has(&image, l.grid(l.chest_y, 39), Color::BLACK));
        let first = l.grid(l.shop_y, 0);
        for color in [
            GOLD,
            Color::rgb(178, 243, 244),
            Color::rgb(218, 224, 245),
            Color::rgb(239, 141, 84),
            RED,
        ] {
            assert!(has(&image, first, color));
        }
        assert!(has(&image, l.header(l.shop_y), Color::WHITE));
    }

    #[test]
    fn corner_and_fullscreen_map_keep_aspect_marker_and_texels() {
        let map = MinimapView {
            width: 2,
            height: 1,
            rgba: &[4, 90, 40, 255, 80, 40, 20, 255],
            player_norm: Vec2::new(0.5, 0.5),
            fullscreen: false,
        };
        let inv = PlayerInventory::new();
        for fullscreen in [false, true] {
            let map = MinimapView { fullscreen, ..map };
            let ui = FullUiScene {
                minimap: Some(map),
                ..bag(&inv)
            };
            let image = draw(960, 540, &ui);
            let l = Layout::new(960, 540, &ui);
            let r = map_area(&image, &l, &ui, map);
            assert!(r.width.abs_diff(r.height * 2) <= 1);
            let c = center(r);
            assert_eq!(pixel(&image, c.x as i32, c.y as i32), GOLD);
            assert_eq!(pixel(&image, r.x + 8, r.y + 8), Color::rgb(4, 90, 40));
            assert_eq!(
                pixel(&image, r.right() as i32 - 8, r.y + 8),
                Color::rgb(80, 40, 20)
            );
            assert_eq!(pixel(&image, r.x - 3, c.y as i32), GOLD);
            let hit = hit_test_inventory_slot(960, 540, &ui, center(l.inventory(0)));
            if fullscreen {
                assert!((c.x - 480.).abs() <= 0.5 && (c.y - 270.).abs() <= 0.5);
                assert_eq!(hit, None);
            } else {
                assert!(r.x > 480 && r.y < 32 && r.right() < i64::from(l.inventory(58).x));
                assert_eq!(hit, Some(0));
            }
        }
    }

    #[test]
    fn small_frames_clip_panels_and_cursor_without_losing_the_last_ingredient() {
        let inv = PlayerInventory::new();
        let entries = [CraftingEntryView {
            recipe_index: 10,
            output_item: 7,
            output_stack: 1,
            ingredients: vec![(3, 1); 41],
            can_craft: true,
        }];
        let mut ui = FullUiScene {
            crafting: Some(CraftingPanelView {
                entries: &entries,
                selected: 0,
                scroll_offset: 0,
                open: true,
            }),
            minimap: Some(MinimapView {
                width: 1,
                height: 1,
                rgba: &[76, 85, 140, 255],
                player_norm: Vec2::new(-1., 5.),
                fullscreen: false,
            }),
            ..bag(&inv)
        };
        let view = ui.inventory.as_mut().unwrap();
        view.cursor_screen = Vec2::ZERO;
        view.cursor_item = Some(stack());
        for (w, h) in [(0, 0), (1, 1), (8, 7), (32, 64), (480, 320)] {
            let image = draw(w, h, &ui);
            assert_eq!(image.pixels.len(), (w * h * 4) as usize);
            if w == 480 {
                let l = Layout::new(w, h, &ui);
                let last = l.grid(l.craft_y + l.pitch, 40);
                assert!(has(&image, last, Color::BLACK));
                assert!(has(&image, Rect::new(0, 0, 10, 10), Color::WHITE));
            }
        }
    }

    #[test]
    fn invalid_minimap_dimensions_are_rejected_before_sampling() {
        let mut image = RgbaImage::new(20, 20);
        for (width, height) in [(0, 0), (2, 2), (u32::MAX, u32::MAX)] {
            let ui = FullUiScene {
                minimap: Some(MinimapView {
                    width,
                    height,
                    rgba: &[1, 2, 3, 4],
                    player_norm: Vec2::ZERO,
                    fullscreen: true,
                }),
                ..Default::default()
            };
            let err =
                render_full_ui(&mut image, &mut TextureCache::new("unused"), &ui).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(image, RgbaImage::new(20, 20));
        }
    }

    #[test]
    fn modal_menu_text_and_button_gaps() {
        let inv = PlayerInventory::new();
        let buttons = [
            MenuButtonView {
                label: "Resume",
                selected: true,
            },
            MenuButtonView {
                label: "Exit",
                selected: false,
            },
        ];
        let ui = FullUiScene {
            menu: Some(MenuOverlayView {
                title: "Paused",
                subtitle: "Choose",
                buttons: &buttons,
            }),
            ..bag(&inv)
        };
        for (w, h) in [(800, 480), (232, 180)] {
            let image = draw(w, h, &ui);
            assert!(has(&image, menu_row(w, h, 2, 0), GOLD));
            assert!(has(&image, menu_row(w, h, 2, 1), ICE));
            for i in 0..2 {
                let r = menu_row(w, h, 2, i + 2);
                assert_eq!(hit_test_menu_button(w, h, &ui, center(r)), Some(i));
                assert_eq!(
                    hit_test_menu_button(w, h, &ui, Vec2::new(r.x as f32, r.bottom() as f32)),
                    None
                );
                assert!(has(
                    &image,
                    inset(r, 5),
                    if i == 0 { GOLD } else { Color::WHITE }
                ));
            }
            let pos = center(Layout::new(w, h, &ui).inventory(0));
            assert_eq!(hit_test_inventory_slot(w, h, &ui, pos), None);
        }
        // Even with no installed font, visible ASCII uses the shared font cache.
        let mut cache = TextureCache::new("missing-ui-test-content");
        for c in '!'..='~' {
            let mut glyph = RgbaImage::new(20, 20);
            let rect = glyph.bounds();
            label(&mut glyph, &mut cache, rect, &c.to_string(), Color::WHITE);
            assert!(has(&glyph, rect, Color::WHITE));
        }
    }

    #[test]
    fn touch_pixels_follow_configured_contact_regions_and_opacity() {
        let mut controls = ControlLayout::default();
        controls.move_stick.center = Vec2::new(12., 330.);
        controls.buttons[0].center = Vec2::new(76., 51.);
        let render = |layout: &ControlLayout| {
            draw(
                800,
                480,
                &FullUiScene {
                    touch_layout: Some(layout),
                    ..Default::default()
                },
            )
        };
        let image = render(&controls);
        for stick in [controls.move_stick, controls.aim_stick] {
            let x = stick.center.x as i32;
            let y = stick.center.y as i32;
            assert!(pixel(&image, x, y).a > pixel(&image, x + 50, y).a);
            assert_ne!(pixel(&image, x + 90, y).a, 0);
            assert_eq!(pixel(&image, x + 91, y).a, 0);
        }
        for b in &controls.buttons {
            let x = b.center.x as i32;
            let y = b.center.y as i32;
            assert!(pixel(&image, x, y).a > 0);
            assert_ne!(pixel(&image, x + 22, y).a, 0);
            assert_eq!(pixel(&image, x + 22, y + 22).a, 0);
            // Text is brighter than the blue fill and rim.
            assert!(
                (y - 7..=y + 7).any(|yy| (x - 20..=x + 20).any(|xx| pixel(&image, xx, yy).r > 190))
            );
        }
        controls.opacity = 0.;
        assert_eq!(render(&controls), RgbaImage::new(800, 480));
    }
}
