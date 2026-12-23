//! Screen-space panels for the software compositor. All coordinates are viewport
//! pixels. Hit tests take the same viewport dimensions and scene as the draw.
#![forbid(unsafe_code)]

use crate::texture_cache::TextureCache;
use std::io;
use tr_core::{Color, IVec2, Rect, Vec2};
use tr_render::software::{RgbaImage, Sprite};
use tr_sim::inventory::{
    ARMOR_SLOTS, COIN_SLOTS, HOTBAR_SLOTS, ItemStack, MAIN_SLOTS, PlayerInventory,
    TOTAL_INVENTORY_SLOTS,
};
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
pub struct FullUiScene<'a> {
    pub inventory: Option<InventoryView<'a>>,
    pub crafting: Option<CraftingPanelView<'a>>,
    pub chest: Option<ChestPanelView<'a>>,
    pub shop: Option<NpcShopPanelView<'a>>,
    pub minimap: Option<MinimapView<'a>>,
    pub menu: Option<MenuOverlayView<'a>>,
    pub touch_layout: Option<&'a ControlLayout>,
}

const COLUMNS: usize = 10;
const STORAGE: usize = COLUMNS * 4;
const VISIBLE_SLOTS: usize = TOTAL_INVENTORY_SLOTS + ARMOR_SLOTS + 5;

struct Layout {
    width: i32,
    pitch: i32,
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
        if inventory {
            rows = rows.max(17);
        }
        let mut columns = if inventory { 14 } else { 11 };
        if ui.minimap.is_some_and(|m| !m.fullscreen) && rows > 0 {
            columns += 3;
        }
        // Leave the center of the world and the lower touch controls visible.
        if inventory && craft.is_some() && !chest && !shop {
            rows = rows.max(31);
        }
        let pitch = (width as i32 / columns)
            .min(height as i32 / ((rows + 2) / 2))
            .clamp(1, 56);
        Self {
            width: width as i32,
            pitch,
            chest_y: chest_start * pitch / 2,
            shop_y: shop_start * pitch / 2,
            craft_y: craft_start * pitch / 2,
        }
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
            self.grid(p / 2, index)
        } else if index < TOTAL_INVENTORY_SLOTS {
            let k = index - MAIN_SLOTS;
            self.cell(
                p / 2 + (COLUMNS + k / COIN_SLOTS) as i32 * p,
                p / 2 + (k % COIN_SLOTS) as i32 * p,
            )
        } else {
            self.cell(
                self.width - p - p / 2,
                p / 2 + (index - TOTAL_INVENTORY_SLOTS) as i32 * p,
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
    if ui.menu.is_some() || ui.minimap.is_some_and(|m| m.fullscreen) {
        return None;
    }
    let layout = Layout::new(w, h, ui);
    (0..count).find(|&i| rect(&layout, i).contains(pixel))
}

/// Main 0..50, coins 50..54, ammo 54..58, armor 58..61, accessories 61..66.
pub fn hit_test_inventory_slot(w: u32, h: u32, ui: &FullUiScene<'_>, pos: Vec2) -> Option<usize> {
    ui.inventory.filter(|v| v.open)?;
    panel_hit(w, h, ui, pos, VISIBLE_SLOTS, Layout::inventory)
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

// Five bits per row, most significant bit on the left. Keep mixed case and
// punctuation legible even if there is no font content installed.
#[rustfmt::skip]
fn glyph(ch: char) -> [u8; 7] {
    match ch {
        'A'=>[14,17,17,31,17,17,17], 'B'=>[30,17,17,30,17,17,30],
        'C'=>[14,17,16,16,16,17,14], 'D'=>[30,17,17,17,17,17,30],
        'E'=>[31,16,16,30,16,16,31], 'F'=>[31,16,16,30,16,16,16],
        'G'=>[14,17,16,23,17,17,15], 'H'=>[17,17,17,31,17,17,17],
        'I'=>[14,4,4,4,4,4,14], 'J'=>[7,2,2,2,2,18,12],
        'K'=>[17,18,20,24,20,18,17], 'L'=>[16,16,16,16,16,16,31],
        'M'=>[17,27,21,21,17,17,17], 'N'=>[17,25,25,21,19,19,17],
        'O'=>[14,17,17,17,17,17,14], 'P'=>[30,17,17,30,16,16,16],
        'Q'=>[14,17,17,17,21,18,13], 'R'=>[30,17,17,30,20,18,17],
        'S'=>[15,16,16,14,1,1,30], 'T'=>[31,4,4,4,4,4,4],
        'U'=>[17,17,17,17,17,17,14], 'V'=>[17,17,17,17,17,10,4],
        'W'=>[17,17,17,21,21,27,17], 'X'=>[17,17,10,4,10,17,17],
        'Y'=>[17,17,10,4,4,4,4], 'Z'=>[31,1,2,4,8,16,31],
        'a'=>[0,0,14,1,15,17,15], 'b'=>[16,16,30,17,17,17,30],
        'c'=>[0,0,15,16,16,16,15], 'd'=>[1,1,15,17,17,17,15],
        'e'=>[0,0,14,17,31,16,14], 'f'=>[6,9,8,28,8,8,8],
        'g'=>[0,0,15,17,15,1,14], 'h'=>[16,16,30,17,17,17,17],
        'i'=>[4,0,12,4,4,4,14], 'j'=>[2,0,6,2,2,18,12],
        'k'=>[16,16,18,20,24,20,18], 'l'=>[12,4,4,4,4,4,14],
        'm'=>[0,0,26,21,21,21,21], 'n'=>[0,0,30,17,17,17,17],
        'o'=>[0,0,14,17,17,17,14], 'p'=>[0,0,30,17,30,16,16],
        'q'=>[0,0,15,17,15,1,1], 'r'=>[0,0,22,25,16,16,16],
        's'=>[0,0,15,16,14,1,30], 't'=>[8,8,28,8,8,9,6],
        'u'=>[0,0,17,17,17,17,15], 'v'=>[0,0,17,17,17,10,4],
        'w'=>[0,0,17,17,21,21,10], 'x'=>[0,0,17,10,4,10,17],
        'y'=>[0,0,17,17,15,1,14], 'z'=>[0,0,31,2,4,8,31],
        '0'=>[14,17,19,21,25,17,14], '1'=>[4,12,4,4,4,4,14],
        '2'=>[14,17,1,2,4,8,31], '3'=>[30,1,1,14,1,1,30],
        '4'=>[2,6,10,18,31,2,2], '5'=>[31,16,16,30,1,1,30],
        '6'=>[14,16,16,30,17,17,14], '7'=>[31,1,2,4,8,8,8],
        '8'=>[14,17,17,14,17,17,14], '9'=>[14,17,17,15,1,1,14],
        ' '=>[0;7], '!'=>[4,4,4,4,4,0,4], '"'=>[10,10,10,0,0,0,0],
        '#'=>[10,10,31,10,31,10,10], '$'=>[4,15,20,14,5,30,4],
        '%'=>[25,25,2,4,8,19,19], '&'=>[12,18,20,8,21,18,13],
        '\''=>[4,4,8,0,0,0,0], '('=>[2,4,8,8,8,4,2], ')'=>[8,4,2,2,2,4,8],
        '*'=>[0,21,14,31,14,21,0], '+'=>[0,4,4,31,4,4,0],
        ','=>[0,0,0,0,0,4,8], '-'=>[0,0,0,31,0,0,0],
        '.'=>[0,0,0,0,0,0,4], '/'=>[1,1,2,4,8,16,16],
        ':'=>[0,4,4,0,4,4,0], ';'=>[0,4,4,0,4,4,8],
        '<'=>[2,4,8,16,8,4,2], '='=>[0,0,31,0,31,0,0],
        '>'=>[8,4,2,1,2,4,8], '@'=>[14,17,23,21,23,16,14],
        '['=>[14,8,8,8,8,8,14], '\\'=>[16,16,8,4,2,1,1],
        ']'=>[14,2,2,2,2,2,14], '^'=>[4,10,17,0,0,0,0],
        '_'=>[0,0,0,0,0,0,31], '\x60'=>[8,4,0,0,0,0,0],
        '{'=>[3,4,4,8,4,4,3], '|'=>[4;7], '}'=>[24,4,4,2,4,4,24],
        '~'=>[0,0,8,21,2,0,0], _=>[14,17,1,2,4,0,4],
    }
}

fn label(image: &mut RgbaImage, r: Rect, text: &str, color: Color, max_scale: u32) {
    let limit = (r.width + 1) / 6;
    let n = text.chars().take(limit as usize + 1).count() as u32;
    let len = n.min(limit);
    if len == 0 {
        return;
    }
    let width = len * 6 - 1;
    let scale = max_scale.min(r.width / width).min(r.height / 7);
    if scale == 0 {
        return;
    }
    let mut x = r.x + ((r.width - width * scale) / 2) as i32;
    let y = r.y + ((r.height - 7 * scale) / 2) as i32;
    for (i, ch) in text.chars().take(len as usize).enumerate() {
        let ch = if n > len && len > 3 && i as u32 >= len - 3 {
            '.'
        } else {
            ch
        };
        for (j, bits) in glyph(ch).into_iter().enumerate() {
            for k in 0..5 {
                if bits & (16 >> k) != 0 {
                    image.fill_rect(
                        Rect::new(
                            x + (k * scale) as i32,
                            y + (j as u32 * scale) as i32,
                            scale,
                            scale,
                        ),
                        color,
                    );
                }
            }
        }
        x += (6 * scale) as i32;
    }
}

fn menu(image: &mut RgbaImage, view: MenuOverlayView<'_>) {
    let (w, h) = (image.width, image.height);
    image.fill_rect(image.bounds(), DIM);
    let row = |i| menu_row(w, h, view.buttons.len(), i);
    let title = Rect::new(0, row(0).y, w, row(0).height);
    let sub = Rect::new(0, row(1).y, w, row(1).height);
    label(image, title, view.title, GOLD, 5);
    label(image, sub, view.subtitle, ICE, 2);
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
            inset(r, 3),
            b.label,
            if b.selected { GOLD } else { Color::WHITE },
            3,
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

// Compact numerals for narrow price badges and stacks on small displays.
fn compact_number(image: &mut RgbaImage, r: Rect, value: &str, color: Color) {
    const DIGITS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 2, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let width = value.len() as u32 * 4 - 1;
    if width > r.width || r.height < 5 {
        label(image, r, "+", color, 1);
        return;
    }
    let x = r.x + ((r.width - width) / 2) as i32;
    let y = r.y + ((r.height - 5) / 2) as i32;
    for (i, d) in value.bytes().enumerate() {
        for (dy, bits) in DIGITS[(d - b'0') as usize].iter().enumerate() {
            for dx in 0..3 {
                if bits & (4 >> dx) != 0 {
                    image.blend_pixel(x + 4 * i as i32 + dx, y + dy as i32, color);
                }
            }
        }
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
}

struct Panels<'a> {
    image: &'a mut RgbaImage,
    cache: &'a mut TextureCache,
    // TextureCache only remembers successful ui() lookups. Avoid retrying
    // missing files for each empty cell during a frame.
    missing: [bool; 6],
}

impl Panels<'_> {
    fn background(&mut self, r: Rect, kind: Back) -> io::Result<()> {
        let (name, edge) = match kind {
            Back::Bag => ("Inventory_Back", Color::rgb(92, 132, 209)),
            Back::Highlight => ("Inventory_Back14", GOLD),
            Back::Coins => ("Inventory_Back2", Color::rgb(221, 173, 86)),
            Back::Ammo => ("Inventory_Back3", Color::rgb(116, 200, 183)),
            Back::Gear => ("Inventory_Back8", Color::rgb(170, 156, 235)),
            Back::Storage => ("Inventory_Back2", Color::rgb(69, 103, 169)),
        };
        if !self.missing[kind as usize] {
            if let Some(tex) = optional(self.cache.ui(name))? {
                let tint = match kind {
                    Back::Highlight => Color::WHITE,
                    Back::Storage => Color::rgba(137, 166, 231, 223),
                    _ => Color::rgba(255, 255, 255, 212),
                };
                blit(self.image, tex, r, tint);
                return Ok(());
            }
            self.missing[kind as usize] = true;
        }
        let fill = match kind {
            Back::Highlight => Color::rgba(120, 89, 43, 222),
            Back::Storage => NAVY,
            _ => Color::rgba(39, 63, 132, 196),
        };
        self.image.fill_rect(r, fill);
        outline(self.image, r, edge);
        outline(self.image, inset(r, 1), Color { a: 90, ..edge });
        Ok(())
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
                compact_number(self.image, badge, &id.to_string(), NAVY);
            }
        }
        Ok(())
    }

    fn count(&mut self, r: Rect, n: u16) -> io::Result<()> {
        let digits = self.cache.stack_digits()?;
        let text = n.to_string();
        let width = r.width.saturating_sub(4);
        let height = (r.height / 3).max(7).min(r.height.saturating_sub(2));
        let y = r.bottom() as i32 - 2 - height as i32;
        let x = r.x + 2;
        let offsets = [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)];
        if text.chars().all(|c| digits.contains_key(&c)) {
            let total = text.chars().map(|c| digits[&c].width + 1).sum::<u32>();
            let tallest = text.chars().map(|c| digits[&c].height).max().unwrap_or(1);
            let scale = (width as f32 / total as f32).min(height as f32 / tallest as f32);
            for (dx, dy) in offsets {
                let tint = if (dx, dy) == (0, 0) {
                    Color::WHITE
                } else {
                    Color::BLACK
                };
                let mut left = 0;
                for c in text.chars() {
                    let tex = &digits[&c];
                    let h = (tex.height as f32 * scale).round() as u32;
                    let dst = Rect::new(
                        x + dx + (left as f32 * scale).round() as i32,
                        y + dy + (height - h) as i32,
                        (tex.width as f32 * scale).round() as u32,
                        h,
                    );
                    blit(self.image, tex, dst, tint);
                    left += tex.width + 1;
                }
            }
        } else {
            let len = text.len() as u32;
            let scale = (width / (len * 6 - 1)).min(height / 7).min(2);
            let (w, h) = if scale == 0 {
                ((len * 4 - 1).min(width), 5)
            } else {
                ((len * 6 - 1) * scale, 7 * scale)
            };
            for (dx, dy) in offsets {
                let tint = if (dx, dy) == (0, 0) {
                    Color::WHITE
                } else {
                    Color::BLACK
                };
                let dst = Rect::new(x + dx, y + dy + height as i32 - h as i32, w, h);
                if scale == 0 {
                    compact_number(self.image, dst, &text, tint);
                } else {
                    label(self.image, dst, &text, tint, scale);
                }
            }
        }
        Ok(())
    }

    fn item(&mut self, r: Rect, id: u16, count: u16, ingredient: bool) -> io::Result<()> {
        if count > 0 {
            self.icon(inset(r, r.width / 6), id)?;
            if (count > 1 || ingredient) && r.width >= 9 {
                self.count(r, count)?;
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
        label(self.image, r, text, color, 2);
    }

    fn inventory(&mut self, l: &Layout, v: InventoryView<'_>) -> io::Result<()> {
        let inv = v.inventory;
        self.heading(l.header(l.pitch / 2), "Inventory", ICE);
        for (i, name, short) in [
            (MAIN_SLOTS, "Coins", "$"),
            (MAIN_SLOTS + COIN_SLOTS, "Ammo", "A"),
            (TOTAL_INVENTORY_SLOTS, "Gear", "G"),
        ] {
            let rect = l.inventory(i);
            let name = if (rect.width as usize + 1) / 6 >= name.len() {
                name
            } else {
                short
            };
            self.heading(Rect::new(rect.x, 0, rect.width, rect.y as u32), name, GOLD);
        }
        let slots = inv.slots.iter().chain(&inv.armor).chain(&inv.accessories);
        for (i, &stack) in slots.take(VISIBLE_SLOTS).enumerate() {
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
            self.background(r, kind)?;
            self.stack(r, stack)?;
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

    fn chest(&mut self, l: &Layout, v: ChestPanelView<'_>) -> io::Result<()> {
        self.heading(l.header(l.chest_y), v.title, GOLD);
        for i in 0..STORAGE {
            let r = l.grid(l.chest_y, i);
            self.background(r, Back::Storage)?;
            self.stack(r, v.items.get(i).copied().flatten())?;
        }
        Ok(())
    }

    fn shop(&mut self, l: &Layout, v: NpcShopPanelView<'_>) -> io::Result<()> {
        self.heading(l.header(l.shop_y - l.pitch / 2), v.npc_name, GOLD);
        self.heading(l.header(l.shop_y), v.dialogue, Color::WHITE);
        for i in 0..STORAGE {
            let r = l.grid(l.shop_y, i);
            self.background(r, Back::Storage)?;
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
                    label(self.image, badge, "Free", color, 1);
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
                    compact_number(
                        self.image,
                        Rect::new(x + coin as i32, y, w - coin, line),
                        &text,
                        color,
                    );
                }
            }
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

fn touch(image: &mut RgbaImage, controls: &ControlLayout) {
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
        label(image, r, text, fade(Color::WHITE, 255), 3);
    }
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
    let inventory = ui.inventory.is_some_and(|i| i.open);
    let panels = ui.chest.is_some_and(|v| v.open)
        || ui.shop.is_some_and(|v| v.open)
        || ui.crafting.is_some_and(|v| v.open);
    let p = l.pitch as u32;
    let left = if inventory {
        12 * p + p / 2
    } else if panels {
        10 * p + p / 2
    } else {
        0
    };
    let right = if inventory {
        w.saturating_sub(p + p / 2)
    } else {
        w
    };
    let width = right.saturating_sub(left).min(w / 3).min(252);
    let height = (h / 3).min(180);
    let pad = (width.min(height) / 6).min(12);
    // The collapsed HUD has life and mana icons along the top edge.
    let top = if inventory || panels {
        0
    } else {
        (h / 8).min(92)
    };
    let area = inset(
        Rect::new((right - width) as i32, top as i32, width, height),
        pad,
    );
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
    let norm = map.player_norm;
    if norm.x.is_finite() && norm.y.is_finite() {
        let center = Vec2::new(
            r.x as f32 + (norm.x.clamp(0., 1.) * (r.width - 1) as f32).round(),
            r.y as f32 + (norm.y.clamp(0., 1.) * (r.height - 1) as f32).round(),
        );
        circle(image, center, 4., Color::BLACK, Color::WHITE);
        circle(image, center, 2., GOLD, GOLD);
    }
    Ok(())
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
    let mut panels = Panels {
        image,
        cache,
        missing: [false; 6],
    };
    let inventory = ui.inventory.filter(|v| v.open);
    if let Some(v) = inventory {
        panels.inventory(&l, v)?;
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
        minimap(panels.image, &l, ui, map)?;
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
        minimap(image, &l, ui, map)?;
    }
    if let Some(controls) = ui.touch_layout {
        touch(image, controls);
    }
    if let Some(v) = ui.menu {
        menu(image, v);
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
                assert_eq!(pixel(&image, gap, r.y).a, 0);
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
        for c in '!'..='~' {
            assert_ne!(glyph(c), [0; 7]);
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
