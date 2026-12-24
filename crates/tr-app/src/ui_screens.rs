//! Menu and full-panel presentation. One layout pass serves both the painter and pointer queries.
#![forbid(unsafe_code)]

use crate::font_renderer::{VanillaFont, draw_nine_slice};
use crate::texture_cache::TextureCache;
use ScreenHit as Hit;
use VanillaFont::{DeathText, ItemStack, MouseText};
use tr_core::{Color, Rect, Vec2};
use tr_render::software::{RgbaImage, Sprite};
use tr_ui::achievements_ui::{AchievementCategory, AchievementsUiState};
use tr_ui::bestiary_ui::{BestiaryFilter, BestiarySort, BestiaryUiState, BestiaryUnlockTier};
use tr_ui::journey_ui::{
    DuplicationCategory, JourneyPowersUiState, JourneyTab, TimePreset, TimeRate,
};
use tr_ui::menus::{
    AppScreen, CharacterColor, CharacterCreateState, ColorPicker, ContentOnboarding, Difficulty,
    MainMenuOption, MenuController, MultiplayerMode, PreviewAnimation, SECRET_SEEDS, SaveTarget,
    WorkshopTab, WorldEvil, WorldSize,
};
use tr_ui::settings::{self, Settings, SettingsTab};

pub struct ScreenRenderContext<'a> {
    pub menu: &'a MenuController,
    pub settings: &'a Settings,
    pub achievements: &'a AchievementsUiState,
    pub bestiary: &'a BestiaryUiState,
    pub journey: &'a JourneyPowersUiState,
    pub pointer: Vec2,
    pub tick: u64,
}

/// Live details are separate from the public preview context and hit geometry.
#[derive(Default)]
pub(crate) struct WorkshopView {
    pub rows: Vec<ModRow>,
    pub wasm_active: usize,
    pub status: String,
    pub error: Option<String>,
}

pub(crate) struct ModRow {
    pub author: String,
    pub description: String,
    pub contents: String,
}

pub(crate) const MOD_ROWS: usize = 4;

/// Sliders return a normalized position, including both endpoints. Save and
/// pack indices address the underlying lists, even after scrolling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScreenHit {
    MainMenuOption(MainMenuOption),
    CharacterPlay(usize),
    CharacterFavorite(usize),
    CharacterCloud(usize),
    CharacterRename(usize),
    CharacterDelete(usize),
    CharacterNew,
    Back,
    CharCreateDifficulty(Difficulty),
    CharCreateGender,
    CharCreateClothingDelta(i32),
    CharCreateHairDelta(i32),
    /// The creator uses menu.selection as an index into CharacterColor::ALL.
    CharCreateColorTarget(CharacterColor),
    /// Hue, saturation, lightness in channel order.
    CharCreateSlider {
        channel: u8,
        value: f32,
    },
    CharCreateRandomize,
    CharCreateSubmit,
    CharCreateNameField,
    WorldPlay(usize),
    WorldFavorite(usize),
    WorldCopySeed(usize),
    WorldRename(usize),
    WorldDelete(usize),
    WorldNew,
    WorldCreateSize(WorldSize),
    WorldCreateDifficulty(Difficulty),
    WorldCreateEvil(WorldEvil),
    WorldCreateSecretSeed(usize),
    WorldCreateNameField,
    WorldCreateSeedField,
    WorldCreateRandomizeSeed,
    WorldCreateSubmit,
    MultiplayerTab(MultiplayerMode),
    MultiplayerConnect,
    /// Host, port, password, maximum players.
    MultiplayerField(u8),
    SettingsTab(SettingsTab),
    SettingsRow(usize),
    SettingsSlider {
        row: usize,
        value: f32,
    },
    SettingsSaveAndExit,
    AchievementCategory(Option<AchievementCategory>),
    /// Absolute row in the filtered list.
    AchievementRow(usize),
    BestiarySearch,
    BestiaryFilter(BestiaryFilter),
    BestiarySort(BestiarySort),
    /// Visible slot for BestiaryUiState::select_visible_slot.
    BestiaryCard(usize),
    BestiaryClose,
    JourneyTab(JourneyTab),
    JourneyResearchSacrifice,
    JourneySearch,
    JourneyCategory(DuplicationCategory),
    JourneyDuplicateItem(u16),
    JourneyTimeFreeze,
    JourneyTimePreset(TimePreset),
    JourneyTimeRate(TimeRate),
    /// God mode, increased range, stop infection, freeze wind, freeze rain.
    JourneyToggle(u8),
    /// Wind, rain, spawn rate, difficulty.
    JourneySlider {
        kind: u8,
        value: f32,
    },
    JourneyClose,
    WorkshopTab(WorkshopTab),
    WorkshopTogglePack(usize),
    WorkshopMovePack {
        index: usize,
        delta: i32,
    },
    WorkshopReload,
    ContentOnboardingContinue,
}

const GOLD: Color = Color::rgb(255, 224, 96);
const WHITE: Color = Color::WHITE;
const PALE: Color = Color::rgb(195, 221, 255);
const GREEN: Color = Color::rgb(122, 255, 167);
const BLUE: Color = Color::rgba(63, 82, 151, 220);
const DARK: Color = Color::rgba(24, 38, 83, 215);
const EDGE: Color = Color::rgb(26, 35, 72);
const ACTIVE: Color = Color::rgba(88, 126, 203, 245);

// Coordinates are in a centered 1280 x 720 canvas. Round both edges only
// once, at the pixel boundary, so adjacent controls stay half-open on touch.
#[derive(Clone, Copy)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
    Area { x, y, w, h }
}

impl Area {
    fn sub(self, x: i32, y: i32, w: i32, h: i32) -> Self {
        area(self.x + x, self.y + y, w, h)
    }
    fn inset(self, d: i32) -> Self {
        self.sub(d, d, self.w - 2 * d, self.h - 2 * d)
    }
    fn band(self, y: i32, h: i32) -> Self {
        self.sub(0, y, self.w, h)
    }
    fn col(self, i: usize, n: usize, gap: i32) -> Self {
        let edge = |k: usize| (self.w + gap) * k as i32 / n as i32;
        self.sub(edge(i), 0, edge(i + 1) - edge(i) - gap, self.h)
    }
    fn center(self, w: i32, h: i32) -> Self {
        self.sub((self.w - w) / 2, (self.h - h) / 2, w, h)
    }
}

struct Paint<'a> {
    dst: &'a mut RgbaImage,
    cache: &'a mut TextureCache,
}

struct Ui<'a> {
    scale: f32,
    origin: Vec2,
    point: Vec2,
    hit: Option<Hit>,
    paint: Option<Paint<'a>>,
}

pub fn hit_test_screen(
    width: u32,
    height: u32,
    ctx: &ScreenRenderContext<'_>,
    point: Vec2,
) -> Option<ScreenHit> {
    if !(point.x >= 0. && point.y >= 0. && point.x < width as f32 && point.y < height as f32) {
        return None;
    }
    let mut ui = Ui::new(width, height, point);
    ui.screen(ctx, None);
    ui.hit
}

pub fn render_screen(dst: &mut RgbaImage, cache: &mut TextureCache, ctx: &ScreenRenderContext<'_>) {
    render_screen_with_mods(dst, cache, ctx, None);
}

pub(crate) fn render_screen_with_mods(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    ctx: &ScreenRenderContext<'_>,
    mods: Option<&WorkshopView>,
) {
    Ui::painter(dst, cache, ctx.pointer).screen(ctx, mods);
}

pub fn render_bestiary_panel(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    ctx: &ScreenRenderContext<'_>,
) {
    Ui::painter(dst, cache, ctx.pointer).bestiary(ctx.bestiary);
}

pub fn render_journey_panel(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    ctx: &ScreenRenderContext<'_>,
) {
    Ui::painter(dst, cache, ctx.pointer).journey(ctx.journey);
}

fn fitted(src: Rect, dst: Rect) -> Rect {
    if src.is_empty() {
        return src;
    }
    let scale = (dst.width as f32 / src.width as f32).min(dst.height as f32 / src.height as f32);
    let w = (scale * src.width as f32).round() as u32;
    let h = (scale * src.height as f32).round() as u32;
    Rect::new(
        dst.x + dst.width.saturating_sub(w) as i32 / 2,
        dst.y + dst.height.saturating_sub(h) as i32 / 2,
        w,
        h,
    )
}

fn blit(dst: &mut RgbaImage, img: &RgbaImage, src: Rect, bounds: Rect, tint: Color) {
    dst.blit_sprite_tinted(
        img,
        src,
        fitted(src, bounds),
        Sprite {
            tint,
            ..Default::default()
        },
    );
}

impl<'a> Ui<'a> {
    fn new(w: u32, h: u32, point: Vec2) -> Self {
        let scale = (w as f32 / 1280.).min(h as f32 / 720.);
        let origin = Vec2::new(
            (w as f32 - 1280. * scale) / 2.,
            (h as f32 - 720. * scale) / 2.,
        );
        Self {
            scale,
            origin,
            point,
            hit: None,
            paint: None,
        }
    }

    fn painter(dst: &'a mut RgbaImage, cache: &'a mut TextureCache, point: Vec2) -> Self {
        let mut ui = Self::new(dst.width, dst.height, point);
        ui.paint = Some(Paint { dst, cache });
        ui
    }

    fn rect(&self, a: Area) -> Rect {
        let x = |v: i32| (self.origin.x + v as f32 * self.scale).round() as i32;
        let y = |v: i32| (self.origin.y + v as f32 * self.scale).round() as i32;
        Rect::new(
            x(a.x),
            y(a.y),
            x(a.x + a.w).saturating_sub(x(a.x)).max(0) as u32,
            y(a.y + a.h).saturating_sub(y(a.y)).max(0) as u32,
        )
    }

    fn over(&self, a: Area) -> bool {
        let r = self.rect(a);
        self.point.x >= r.x as f32
            && self.point.y >= r.y as f32
            && self.point.x < r.right() as f32
            && self.point.y < r.bottom() as f32
    }

    fn target(&mut self, a: Area, hit: Hit) -> bool {
        let hover = self.over(a);
        if hover {
            self.hit = Some(hit);
        }
        hover
    }

    fn fill(&mut self, a: Area, color: Color) {
        let r = self.rect(a);
        if let Some(p) = &mut self.paint {
            p.dst.fill_rect(r, color);
        }
    }

    fn panel(&mut self, a: Area, fill: Color, edge: Color) {
        let r = self.rect(a);
        let Some(p) = &mut self.paint else { return };
        if let Ok(tex) = p.cache.ui_path("UI/PanelBackground.xnb") {
            draw_nine_slice(p.dst, tex, r, 12, fill);
        } else {
            p.dst.fill_rect(r, fill);
        }
        if let Ok(tex) = p.cache.ui_path("UI/PanelBorder.xnb") {
            draw_nine_slice(p.dst, tex, r, 12, edge);
        } else {
            for line in [
                a.band(0, 2),
                a.band(a.h - 2, 2),
                a.sub(0, 0, 2, a.h),
                a.sub(a.w - 2, 0, 2, a.h),
            ] {
                self.fill(line, edge);
            }
        }
    }

    fn sprite(&mut self, a: Area, path: &str, src: Option<Rect>, tint: Color) -> bool {
        let r = self.rect(a);
        let Some(p) = &mut self.paint else {
            return false;
        };
        let Ok(tex) = p.cache.ui_path(path) else {
            return false;
        };
        blit(p.dst, tex, src.unwrap_or_else(|| tex.bounds()), r, tint);
        true
    }
    fn icon(&mut self, a: Area, path: &str) -> bool {
        self.sprite(a, path, None, WHITE)
    }
    fn item(&mut self, a: Area, id: u16) {
        let r = self.rect(a);
        if let Some(p) = &mut self.paint
            && let Ok(tex) = p.cache.item(id)
        {
            blit(p.dst, tex, tex.bounds(), r, WHITE);
        } else {
            self.small(a, &id.to_string(), PALE);
        }
    }

    // Measure the actual face, including the bitmap fallback. Ellipsize long
    // save names/paths at scalar boundaries before they become unreadable.
    fn text(&mut self, a: Area, text: &str, font: VanillaFont, height: f32, color: Color) {
        let r = self.rect(a);
        let Some(p) = &mut self.paint else { return };
        if text.is_empty() || r.width < 5 || r.height < 5 {
            return;
        }
        let fonts = p.cache.font_cache();
        let text = text.lines().next().unwrap_or_default();
        let (w, h) = fonts.measure_text(font, text, 1.);
        if w <= 0. || h <= 0. {
            return;
        }
        let max_scale = (height * self.scale / h).min((r.height - 2) as f32 / h);
        let limit = (r.width - 4) as f32;
        let mut scale = max_scale.min(limit / (w + 2.));
        let mut short;
        let label = if scale < max_scale * 0.74 {
            let mut len =
                ((limit / (max_scale * w) * text.chars().count() as f32) as usize).min(256);
            short = text.chars().take(len).collect::<String>();
            loop {
                short.push_str("...");
                scale = max_scale.min(limit / (fonts.measure_text(font, &short, 1.).0 + 2.));
                if scale >= max_scale * 0.85 || len == 0 {
                    break;
                }
                short.truncate(short.len() - 3);
                short.pop();
                len -= 1;
            }
            &short
        } else {
            text
        };
        let offset = if fonts.get(font).is_some() {
            0.09 * h * scale
        } else {
            0.
        };
        fonts.draw_text_centered_outlined(
            p.dst,
            font,
            label,
            r.x as f32 + r.width as f32 / 2.,
            r.y as f32 + r.height as f32 / 2. + offset,
            scale,
            color,
            Color::BLACK,
        );
    }
    fn label(&mut self, a: Area, s: &str, color: Color) {
        self.text(a, s, MouseText, 30., color);
    }
    fn small(&mut self, a: Area, s: &str, color: Color) {
        self.text(a, s, ItemStack, 23., color);
    }
    fn paragraph(&mut self, a: Area, s: &str, lines: usize) {
        let r = self.rect(a);
        let Some(p) = &mut self.paint else { return };
        let h = a.h / lines as i32;
        let fonts = p.cache.font_cache();
        let scale = self.scale * (h - 2) as f32 / fonts.measure_text(MouseText, "M", 1.).1;
        let wrapped = fonts.wrap_text(MouseText, s, scale, r.width.saturating_sub(6) as f32);
        for (i, line) in wrapped.iter().take(lines).enumerate() {
            self.label(a.band(h * i as i32, h), line, WHITE);
        }
    }

    fn control(&mut self, a: Area, hit: Hit, selected: bool) -> Color {
        let hover = self.target(a, hit);
        self.panel(
            a,
            if hover || selected { ACTIVE } else { DARK },
            if hover {
                GOLD
            } else if selected {
                PALE
            } else {
                EDGE
            },
        );
        if hover || selected { GOLD } else { WHITE }
    }
    fn button(&mut self, a: Area, hit: Hit, label: &str, selected: bool) {
        let color = self.control(a, hit, selected);
        self.label(a.inset(4), label, color);
    }
    fn field(&mut self, a: Area, hit: Hit, name: &str, value: &str) {
        let color = self.control(a, hit, false);
        self.label(a.sub(6, 0, 135, a.h), name, PALE);
        self.fill(a.sub(145, 8, 2, a.h - 16), BLUE);
        self.label(a.sub(152, 2, a.w - 160, a.h - 4), value, color);
    }
    fn frame(&mut self, title: &str, width: i32) -> Area {
        let body = area((1280 - width) / 2, 78, width, 556);
        self.panel(body, BLUE, EDGE);
        self.text(area(160, 7, 960, 68), title, DeathText, 65., WHITE);
        body.inset(20)
    }
    fn footer(&mut self, buttons: &[(&str, Hit)]) {
        let row = area(0, 646, 1280, 58).center((buttons.len() as i32 * 286).min(870), 58);
        for (i, &(label, hit)) in buttons.iter().enumerate() {
            let a = row.col(i, buttons.len(), 16);
            let c = self.control(a, hit, false);
            let text = if hit == Hit::CharCreateRandomize {
                self.icon(a.sub(18, 14, 30, 30), "UI/CharCreation/Randomize.xnb");
                a.sub(52, 2, a.w - 66, a.h - 4)
            } else {
                a.inset(3)
            };
            self.text(text, label, MouseText, 39., c);
        }
    }

    fn progress(&mut self, a: Area, value: f32) {
        self.fill(a, DARK);
        let track = a.inset(2);
        let w = (track.w as f32 * value.clamp(0., 1.)).round() as i32;
        self.fill(track.sub(0, 0, w, track.h), Color::rgb(53, 208, 145));
        self.fill(
            track.sub(0, 0, w, (track.h / 3).max(1)),
            Color::rgb(152, 255, 254),
        );
    }

    fn slider(
        &mut self,
        a: Area,
        value: f32,
        hit: impl FnOnce(f32) -> Hit,
        gradient: impl Fn(f32) -> Color,
    ) {
        let track = a.center(a.w - 18, 14);
        let pixels = self.rect(track);
        let span = pixels.width.saturating_sub(1).max(1) as f32;
        let pos = ((self.point.x - pixels.x as f32) / span).clamp(0., 1.);
        let hover = self.target(a, hit(pos));
        if self.paint.is_none() {
            return;
        }
        self.fill(track.inset(-2), EDGE);
        if let Some(p) = &mut self.paint {
            for i in 0..pixels.width {
                p.dst.fill_rect(
                    Rect::new(pixels.x + i as i32, pixels.y, 1, pixels.height),
                    gradient(i as f32 / span),
                );
            }
        }
        let thumb = a.sub(
            2 + ((track.w - 1) as f32 * value.clamp(0., 1.)) as i32,
            (a.h - 30) / 2,
            14,
            30,
        );
        self.fill(thumb, EDGE);
        self.fill(thumb.inset(3), if hover { GOLD } else { WHITE });
    }

    fn scroll(&mut self, a: Area, first: usize, visible: usize, total: usize) {
        if total <= visible {
            return;
        }
        self.panel(a, DARK, EDGE);
        let height = (a.h as usize * visible / total).max(18) as i32;
        let y = ((a.h - height) as usize * first.min(total - visible) / (total - visible)) as i32;
        self.panel(a.band(y, height), ACTIVE, PALE);
    }

    fn screen(&mut self, ctx: &ScreenRenderContext<'_>, mods: Option<&WorkshopView>) {
        use AppScreen::*;
        let m = ctx.menu;
        if ctx.bestiary.open {
            return self.bestiary(ctx.bestiary);
        }
        if ctx.journey.open {
            return self.journey(ctx.journey);
        }
        if ctx.achievements.open || m.screen == Achievements {
            return self.achievements(ctx.achievements);
        }
        if let Some(target) = &m.pending_delete {
            let hit = match target {
                SaveTarget::Character(_) => Hit::CharacterDelete(m.selection),
                SaveTarget::World(_) => Hit::WorldDelete(m.selection),
            };
            self.panel(area(360, 244, 560, 232), BLUE, EDGE);
            self.label(
                area(380, 278, 520, 64),
                "Permanently delete this save?",
                WHITE,
            );
            self.button(area(390, 376, 240, 60), Hit::Back, "Cancel", false);
            self.button(area(650, 376, 240, 60), hit, "Delete", false);
            return;
        }
        match m.screen {
            Title | MainMenu => self.main_menu(m, ctx.tick),
            CharacterSelect | PlayerSelect => self.saves(m, false, ctx.tick),
            WorldSelect => self.saves(m, true, ctx.tick),
            PlayerCreate | CharacterCreate => self.creator(m, ctx.tick),
            WorldCreate => self.world_creator(m, ctx.tick),
            WorldGenProgress => self.generation(m, ctx.tick),
            MultiplayerMenu | MultiplayerConnect => self.multiplayer(m),
            Settings => self.settings(m, ctx.settings),
            Workshop => self.workshop(m, mods),
            ContentOnboarding => self.onboarding(m),
            Credits => self.credits(m),
            Pause => {
                self.panel(area(430, 227, 420, 266), BLUE, EDGE);
                self.text(area(450, 244, 380, 68), "Paused", DeathText, 60., WHITE);
                self.button(
                    area(460, 320, 360, 64),
                    Hit::Back,
                    "Resume",
                    m.selection == 0,
                );
                self.button(
                    area(460, 400, 360, 64),
                    Hit::SettingsSaveAndExit,
                    "Save & Exit",
                    m.selection == 1,
                );
            }
            InGame | Achievements => return,
        }
        if let Some(err) = &m.last_error {
            // Reserve a header notification without covering interactive controls.
            self.panel(area(8, 10, 275, 54), DARK, EDGE);
            self.small(area(14, 16, 263, 42), err, Color::rgb(255, 152, 135));
        }
    }

    fn main_menu(&mut self, m: &MenuController, tick: u64) {
        let bob = ((tick % 360) as f32 * std::f32::consts::TAU / 360.).sin();
        let logo = area(0, 21 + (bob * 6.) as i32, 1280, 207).center(626 + (bob * 10.) as i32, 200);
        if !self.icon(logo, "Logo.xnb") {
            self.text(logo, "Terraria", DeathText, 126., GREEN);
        }
        let legacy = m.screen == AppScreen::Title;
        let mut row = 0;
        for (option, (label, w)) in MainMenuOption::ALL.into_iter().zip([
            ("Single Player", 248),
            ("Multiplayer", 228),
            ("Achievements", 282),
            ("Workshop", 206),
            ("Settings", 174),
            ("Credits", 158),
            ("Exit", 104),
        ]) {
            if legacy
                && matches!(
                    option,
                    MainMenuOption::Achievements
                        | MainMenuOption::Workshop
                        | MainMenuOption::Credits
                )
            {
                continue;
            }
            let a = area(640 - w / 2, 241 + row * 60, w, 60);
            let hover = self.target(a, Hit::MainMenuOption(option));
            let focused = m.selection == row as usize && !self.over(area(480, 241, 320, 420));
            self.text(
                a,
                label,
                DeathText,
                if hover { 58. } else { 51. },
                if hover || focused { GOLD } else { WHITE },
            );
            row += 1;
        }
        self.label(area(8, 674, 138, 38), "v1.4.6.2", WHITE);
        for i in 0..8 {
            let a = area(993 + i * 34, 673, 32, 32);
            let y = if self.over(a) { 26 } else { 0 };
            self.sprite(
                a,
                "UI/TitleLinkButtons.xnb",
                Some(Rect::new(i * 30, y, 28, 24)),
                WHITE,
            );
        }
    }

    fn saves(&mut self, m: &MenuController, worlds: bool, tick: u64) {
        let body = self.frame(
            if worlds {
                "Select World"
            } else {
                "Select Player"
            },
            874,
        );
        let n = if worlds {
            m.worlds.len()
        } else {
            m.characters.len()
        };
        let first = m.selection.saturating_sub(3).min(n.saturating_sub(4));
        self.scroll(body.sub(body.w - 14, 0, 14, body.h), first, 4, n);
        if n == 0 {
            self.label(
                body,
                if worlds {
                    "No worlds found"
                } else {
                    "No players found"
                },
                PALE,
            );
        }
        for i in first..n.min(first + 4) {
            let a = body.sub(
                0,
                130 * (i - first) as i32,
                body.w - if n > 4 { 24 } else { 0 },
                122,
            );
            self.panel(
                a,
                if self.over(a) { ACTIVE } else { DARK },
                if m.selection == i { PALE } else { EDGE },
            );
            let portrait = a.sub(9, 9, 104, 104);
            self.panel(portrait, BLUE, EDGE);
            let (name, difficulty, favorite, actions) = if worlds {
                let w = &m.worlds[i];
                let tree = match (w.hardmode, w.evil_is_crimson) {
                    (false, false) => "UI/IconCorruption.xnb",
                    (false, true) => "UI/IconCrimson.xnb",
                    (true, false) => "UI/IconHallowCorruption.xnb",
                    (true, true) => "UI/IconHallowCrimson.xnb",
                };
                self.icon(portrait.inset(5), tree);
                self.small(
                    a.sub(126, 45, 153, 30),
                    &format!("{:?} World", w.size),
                    WHITE,
                );
                self.small(
                    a.sub(284, 45, a.w - 300, 30),
                    &format!("Seed  {}", w.seed),
                    PALE,
                );
                (
                    &w.name,
                    w.difficulty,
                    w.favorite,
                    [
                        Hit::WorldPlay(i),
                        Hit::WorldFavorite(i),
                        Hit::WorldCopySeed(i),
                        Hit::WorldRename(i),
                        Hit::WorldDelete(i),
                    ],
                )
            } else {
                let c = &m.characters[i];
                // CharacterSummary does not carry player cosmetics or a clock.
                self.player(portrait.inset(3), &CharacterCreateState::default(), tick);
                self.icon(a.sub(131, 47, 24, 24), "Heart.xnb");
                self.small(
                    a.sub(158, 45, 100, 30),
                    &format!("{} HP", c.max_life),
                    WHITE,
                );
                self.icon(a.sub(275, 47, 24, 24), "Mana.xnb");
                self.small(
                    a.sub(302, 45, 128, 30),
                    &format!("{} Mana", c.max_mana),
                    WHITE,
                );
                self.small(a.sub(445, 45, 231, 30), "Play Time  --:--:--", PALE);
                (
                    &c.name,
                    c.difficulty,
                    c.favorite,
                    [
                        Hit::CharacterPlay(i),
                        Hit::CharacterFavorite(i),
                        Hit::CharacterCloud(i),
                        Hit::CharacterRename(i),
                        Hit::CharacterDelete(i),
                    ],
                )
            };
            self.label(a.sub(122, 6, a.w - 321, 36), name, WHITE);
            let badge = a.sub(a.w - 185, 8, 172, 33);
            self.panel(badge, BLUE, EDGE);
            self.small(
                badge,
                &format!("{difficulty:?}"),
                difficulty_color(difficulty),
            );
            self.fill(a.sub(125, 42, a.w - 139, 2), BLUE);
            let middle = if worlds {
                "Seed"
            } else if m.characters[i].cloud {
                "CloudActive"
            } else {
                "CloudInactive"
            };
            for (j, (action, icon)) in actions
                .into_iter()
                .zip([
                    "Play",
                    if favorite {
                        "FavoriteActive"
                    } else {
                        "FavoriteInactive"
                    },
                    middle,
                    "Rename",
                    "Delete",
                ])
                .enumerate()
            {
                let b = a.sub(
                    if j == 4 {
                        a.w - 61
                    } else {
                        125 + j as i32 * 54
                    },
                    76,
                    48,
                    42,
                );
                let color = self.control(b, action, false);
                if !self.icon(b.inset(5), &format!("UI/Button{icon}.xnb")) {
                    self.small(
                        b,
                        [
                            "Play",
                            "Fav",
                            if worlds { "Seed" } else { "Cloud" },
                            "Edit",
                            "Del",
                        ][j],
                        color,
                    );
                }
            }
        }
        self.footer(&[
            ("Back", Hit::Back),
            (
                "New",
                if worlds {
                    Hit::WorldNew
                } else {
                    Hit::CharacterNew
                },
            ),
        ]);
    }

    fn player(&mut self, a: Area, c: &CharacterCreateState, tick: u64) {
        let bounds = self.rect(a);
        let Some(p) = &mut self.paint else { return };
        let frame = match c.preview_animation {
            PreviewAnimation::Idle => 0,
            PreviewAnimation::Jump => 5,
            PreviewAnimation::Walk => 6 + ((tick / 6) % 14) as i32,
        };
        let style = if c.clothing_style >= 8 {
            8 + u8::from(!c.male)
        } else {
            c.clothing_style % 4 + 4 * u8::from(!c.male)
        };
        let cell = |x, y| Rect::new(x * 40, y * 56, 40, 54);
        let legs = cell(0, frame);
        let torso = cell(i32::from(frame == 5), 0);
        let (x, y) = match frame {
            0 => (2, 0),
            5 => (2, 1),
            6 | 7 | 18 | 19 => (4, 1),
            8 | 17 => (3, 1),
            9 | 16 => (5, 1),
            _ => (6, 1),
        };
        let far = cell(x, y + 2);
        let near = cell(x, y);
        let mut upper = bounds;
        if matches!(frame,7..=9|14..=16) {
            upper.y -= (bounds.height / 27) as i32;
        }
        let skin = if c.male { 0 } else { 4 };
        for (variant, part, src, dest, tint) in [
            (skin, 7, far, upper, c.shirt_color),
            (style, 4, far, upper, c.undershirt_color),
            (skin, 5, far, upper, c.skin_color),
            (skin, 10, legs, bounds, c.skin_color),
            (style, 11, legs, bounds, c.pants_color),
            (style, 12, legs, bounds, c.shoe_color),
            (skin, 3, torso, upper, c.skin_color),
            (style, 8, torso, upper, c.undershirt_color),
            (style, 6, torso, upper, c.shirt_color),
            (0, 0, legs, bounds, c.skin_color),
            (0, 1, legs, bounds, WHITE),
            (0, 2, legs, bounds, c.eye_color),
            (0, 255, cell(0, (frame - 6).max(0)), bounds, c.hair_color),
            (skin, 7, near, upper, c.shirt_color),
            (style, 4, near, upper, c.undershirt_color),
            (skin, 5, near, upper, c.skin_color),
        ] {
            let image = if part == 255 {
                p.cache.player_hair(c.hair_style)
            } else {
                p.cache.player_part(variant, part)
            };
            if let Ok(img) = image {
                blit(p.dst, img, src, dest, tint);
            }
        }
    }

    fn creator(&mut self, m: &MenuController, tick: u64) {
        let a = self.frame("Create Player", 868);
        let c = &m.character_create;
        let preview = a.sub(0, 0, 176, 210);
        self.panel(preview, DARK, EDGE);
        self.player(preview.inset(5), c, tick);
        let options = a.sub(192, 0, a.w - 192, 210);
        self.field(
            options.band(0, 48),
            Hit::CharCreateNameField,
            "Name",
            &c.name,
        );
        for (i, d) in Difficulty::CHARACTER.into_iter().enumerate() {
            let b = options.band(58, 48).col(i, 4, 6);
            self.control(b, Hit::CharCreateDifficulty(d), c.difficulty == d);
            self.label(b.inset(5), &format!("{d:?}"), difficulty_color(d));
        }
        let gender = options.sub(0, 116, 144, 94);
        self.control(gender, Hit::CharCreateGender, false);
        let sex = if c.male { "Male" } else { "Female" };
        self.icon(
            gender.band(7, 48),
            &format!("UI/CharCreation/ClothStyle{sex}.xnb"),
        );
        self.label(gender.band(55, 34), sex, WHITE);
        for (row, name, id, action) in [
            (
                0,
                "Clothing Style",
                u16::from(c.clothing_style) + 1,
                Hit::CharCreateClothingDelta as fn(i32) -> Hit,
            ),
            (1, "Hair Style", c.hair_style, Hit::CharCreateHairDelta),
        ] {
            let line = options.sub(156, 116 + row * 50, options.w - 156, 44);
            self.button(line.sub(0, 0, 60, 44), action(-1), "<", false);
            self.label(
                line.sub(63, 0, line.w - 126, 44),
                &format!("{name}   {id}"),
                WHITE,
            );
            self.button(line.sub(line.w - 60, 0, 60, 44), action(1), ">", false);
        }

        let target = CharacterColor::ALL
            .get(m.selection)
            .copied()
            .unwrap_or(CharacterColor::Hair);
        for (i, t) in CharacterColor::ALL.into_iter().enumerate() {
            let b = a.band(226, 90).col(i, 7, 5);
            let tint = self.control(b, Hit::CharCreateColorTarget(t), t == target);
            let swatch = c.color_picker(t).to_rgb();
            let name = if t == CharacterColor::Eyes {
                "Eye".into()
            } else {
                format!("{t:?}")
            };
            let icon = b.sub(19, 10, 40, 40);
            if t == CharacterColor::Eyes {
                self.icon(icon, "UI/CharCreation/ColorEyeBack.xnb");
            }
            self.sprite(
                icon,
                &format!("UI/CharCreation/Color{name}.xnb"),
                None,
                swatch,
            );
            self.panel(b.sub(65, 17, 27, 27), swatch, EDGE);
            self.small(b.band(51, 32), &format!("{t:?}"), tint);
        }
        let picker = c.color_picker(target);
        for (channel, (name, value)) in [
            ("Hue", picker.hue),
            ("Saturation", picker.saturation),
            ("Lightness", picker.lightness),
        ]
        .into_iter()
        .enumerate()
        {
            let line = a.band(333 + channel as i32 * 62, 55);
            self.panel(line, DARK, EDGE);
            self.label(line.sub(4, 0, 144, 55), name, WHITE);
            self.slider(
                line.sub(151, 5, line.w - 247, 45),
                value,
                |value| Hit::CharCreateSlider {
                    channel: channel as u8,
                    value,
                },
                |v| {
                    match channel {
                        0 => ColorPicker::new(v, 1., 0.5),
                        1 => ColorPicker {
                            saturation: v,
                            ..picker
                        },
                        _ => ColorPicker {
                            lightness: v,
                            ..picker
                        },
                    }
                    .to_rgb()
                },
            );
            self.small(line.sub(line.w - 89, 0, 80, 55), &percent(value), WHITE);
        }
        self.footer(&[
            ("Back", Hit::Back),
            ("Randomize", Hit::CharCreateRandomize),
            ("Create", Hit::CharCreateSubmit),
        ]);
    }

    fn world_creator(&mut self, m: &MenuController, tick: u64) {
        let a = self.frame("Create World", 868);
        let w = &m.world_create;
        let sizes = [WorldSize::Small, WorldSize::Medium, WorldSize::Large];
        let evils = [WorldEvil::Random, WorldEvil::Corruption, WorldEvil::Crimson];
        let size = w.size().unwrap_or_default();
        let evil = evils.get(w.evil_mode as usize).copied().unwrap_or_default();
        let diff = |d| match d {
            Difficulty::Journey => "Creative",
            Difficulty::Expert => "Expert",
            Difficulty::Master => "Master",
            _ => "Normal",
        };
        let preview = a.sub(0, 0, 144, 144);
        let mode = diff(w.difficulty);
        for layer in [
            format!("Size{size:?}"),
            format!("Difficulty{mode}1"),
            format!("Evil{evil:?}"),
            format!("Difficulty{mode}2"),
        ] {
            if layer == "DifficultyCreative1" {
                continue;
            }
            self.icon(
                preview.inset(7),
                &format!("UI/WorldCreation/Preview{layer}.xnb"),
            );
        }
        self.icon(preview, "UI/WorldCreation/PreviewBorder.xnb");
        self.field(
            a.sub(165, 6, a.w - 165, 60),
            Hit::WorldCreateNameField,
            "World Name",
            &w.name,
        );
        self.field(
            a.sub(165, 78, a.w - 237, 60),
            Hit::WorldCreateSeedField,
            "Seed",
            &w.seed,
        );
        let random = a.sub(a.w - 60, 78, 60, 60);
        self.control(random, Hit::WorldCreateRandomizeSeed, false);
        if !self.icon(random.inset(8), "UI/WorldCreation/IconRandomSeed.xnb") {
            self.label(random, "?", WHITE);
        }
        for (i, s) in sizes.into_iter().enumerate() {
            self.world_option(
                a.band(158, 62).col(i, 3, 10),
                Hit::WorldCreateSize(s),
                size == s,
                &format!("Size{s:?}"),
                &format!("{s:?}"),
            );
        }
        for (i, d) in Difficulty::WORLD.into_iter().enumerate() {
            self.world_option(
                a.band(230, 62).col(i, 4, 10),
                Hit::WorldCreateDifficulty(d),
                d == w.difficulty,
                &format!("Difficulty{}", diff(d)),
                &format!("{d:?}"),
            );
        }
        for (i, e) in evils.into_iter().enumerate() {
            self.world_option(
                a.band(302, 62).col(i, 3, 10),
                Hit::WorldCreateEvil(e),
                evil == e,
                &format!("Evil{e:?}"),
                &format!("{e:?}"),
            );
        }
        let mut caption = "Secret Seeds";
        // Keep indices aligned with WorldCreateState::select_secret_seed.
        for (i, name) in [
            "ForTheWorthy",
            "NotTheBees",
            "Drunk",
            "Celebration",
            "TheConstant",
            "NoTraps",
            "Remix",
            "Everything",
        ]
        .into_iter()
        .enumerate()
        {
            let b = a.band(416, 94).col(i, 8, 9);
            self.control(b, Hit::WorldCreateSecretSeed(i), w.seed == SECRET_SEEDS[i]);
            if self.over(b) {
                caption = SECRET_SEEDS[i];
            }
            let src = (name == "Everything").then(|| {
                let frame = ((tick / 6) % 105) as i32;
                Rect::new(frame % 7 * 62, frame / 7 * 64, 60, 60)
            });
            if !self.sprite(
                b.inset(11),
                &format!("UI/WorldCreation/Seed_{name}.xnb"),
                src,
                WHITE,
            ) {
                self.small(b, &(i + 1).to_string(), WHITE);
            }
        }
        self.icon(
            a.sub(214, 372, 38, 38),
            if w.seed.eq_ignore_ascii_case("skyblock") {
                "UI/WorldCreation/Seed_Skyblock.xnb"
            } else {
                "UI/WorldCreation/Seed_Secret.xnb"
            },
        );
        self.label(a.sub(256, 371, a.w - 512, 41), caption, PALE);
        self.footer(&[("Back", Hit::Back), ("Create", Hit::WorldCreateSubmit)]);
    }

    fn world_option(&mut self, b: Area, hit: Hit, selected: bool, icon: &str, label: &str) {
        let color = self.control(b, hit, selected);
        self.icon(
            b.sub(11, 10, 42, 42),
            &format!("UI/WorldCreation/Icon{icon}.xnb"),
        );
        self.label(b.sub(57, 5, b.w - 65, 52), label, color);
    }

    fn generation(&mut self, m: &MenuController, tick: u64) {
        let g = &m.world_gen;
        let a = area(270, 215, 740, 290);
        self.panel(a, BLUE, EDGE);
        self.text(a.sub(20, 14, 700, 70), &g.world_name, DeathText, 62., WHITE);
        self.label(a.sub(25, 87, 690, 40), &g.step_label, PALE);
        let bar = a.sub(44, 150, 652, 26);
        let pulse = (((tick % 90) as f32 * std::f32::consts::TAU / 90.).sin() * 25. + 64.) as u8;
        self.panel(bar.inset(-7), Color::rgba(48, 255, 216, pulse), EDGE);
        self.progress(bar, g.progress());
        self.progress(a.sub(44, 196, 652, 10), g.sub_progress());
        self.text(
            a.band(221, 52),
            &percent(g.progress()),
            MouseText,
            44.,
            GREEN,
        );
    }

    fn multiplayer(&mut self, m: &MenuController) {
        let a = self.frame("Multiplayer", 700);
        let c = &m.multiplayer;
        let mode = m.multiplayer_mode.unwrap_or(
            if m.selection == 1 && m.screen == AppScreen::MultiplayerMenu {
                MultiplayerMode::HostAndPlay
            } else {
                MultiplayerMode::JoinViaIp
            },
        );
        for (i, (tab, title)) in [
            (MultiplayerMode::JoinViaIp, "Join via IP"),
            (MultiplayerMode::HostAndPlay, "Host & Play"),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(
                a.band(0, 68).col(i, 2, 10),
                Hit::MultiplayerTab(tab),
                title,
                mode == tab,
            );
        }
        let host = mode == MultiplayerMode::HostAndPlay;
        if host {
            self.field(
                a.band(110, 64),
                Hit::MultiplayerField(3),
                "Max Players",
                &c.max_players.to_string(),
            );
        } else {
            self.field(
                a.band(110, 64),
                Hit::MultiplayerField(0),
                "IP Address",
                &c.host,
            );
        }
        self.field(
            a.band(191, 64),
            Hit::MultiplayerField(1),
            "Port",
            &c.port.to_string(),
        );
        self.field(
            a.band(272, 64),
            Hit::MultiplayerField(2),
            "Password",
            &"*".repeat(c.password.chars().take(32).count()),
        );
        self.paragraph(a.band(375, 108), &c.status_message, 3);
        self.footer(&[
            ("Back", Hit::Back),
            (
                if host { "Host & Play" } else { "Connect" },
                Hit::MultiplayerConnect,
            ),
        ]);
    }

    fn settings(&mut self, m: &MenuController, s: &Settings) {
        let a = self.frame("Settings", 894);
        for (i, t) in SettingsTab::ALL.into_iter().enumerate() {
            self.button(
                a.band(0, 53).col(i, 6, 5),
                Hit::SettingsTab(t),
                &format!("{t:?}"),
                t == m.settings_tab,
            );
        }
        let rows = settings_rows(m.settings_tab, s);
        let stride = (452 / rows.len() as i32).min(82);
        for (i, (label, setting)) in rows.into_iter().enumerate() {
            let line = a.band(65 + i as i32 * stride, stride - 5);
            self.panel(line, DARK, EDGE);
            self.label(line.sub(12, 0, 300, line.h), label, WHITE);
            match setting {
                Setting::Choice(value) => {
                    self.button(
                        line.sub(415, 3, 406, line.h - 6),
                        Hit::SettingsRow(i),
                        &value,
                        false,
                    );
                }
                Setting::Toggle(on) => {
                    self.toggle(line.sub(567, 3, 254, line.h - 6), Hit::SettingsRow(i), on);
                }
                Setting::Slider(v, val) => {
                    if m.settings_tab == SettingsTab::Cursor {
                        self.panel(
                            line.sub(315, 5, 52, line.h - 10),
                            if i < 3 {
                                s.cursor_color
                            } else {
                                s.cursor_border_color
                            },
                            PALE,
                        );
                    }
                    self.slider(
                        line.sub(374, 0, 346, line.h),
                        v,
                        |value| Hit::SettingsSlider { row: i, value },
                        |x| volume_bar(x, v),
                    );
                    self.small(line.sub(724, 0, 116, line.h), &val, WHITE);
                }
            }
        }
        if matches!(m.settings_return, AppScreen::Pause | AppScreen::InGame) {
            self.footer(&[
                ("Back", Hit::Back),
                ("Save & Exit", Hit::SettingsSaveAndExit),
            ]);
        } else {
            self.footer(&[("Back", Hit::Back)]);
        }
    }

    fn toggle(&mut self, a: Area, hit: Hit, on: bool) {
        let hover = self.target(a, hit);
        self.panel(
            a,
            if on { Color::rgb(41, 115, 106) } else { BLUE },
            if hover { GOLD } else { EDGE },
        );
        let knob = a.sub(if on { a.w - 34 } else { 6 }, (a.h - 25) / 2, 28, 25);
        self.panel(knob, if on { GREEN } else { PALE }, EDGE);
        self.label(
            a,
            if on { "On" } else { "Off" },
            if hover { GOLD } else { WHITE },
        );
    }

    fn achievements(&mut self, state: &AchievementsUiState) {
        let a = self.frame("Achievements", 962);
        let tabs = a.sub(0, 0, a.w - 122, 48);
        for (i, category) in std::iter::once(None)
            .chain(AchievementCategory::ALL.map(Some))
            .enumerate()
        {
            let tab = tabs.col(i, 5, 5);
            let selected = state.category_filter == category;
            let color = self.control(tab, Hit::AchievementCategory(category), selected);
            if let Some(category) = category {
                let frame = Rect::new((i as i32 - 1) * 34, if selected { 0 } else { 34 }, 32, 32);
                self.sprite(
                    tab.sub(7, 8, 32, 32),
                    "UI/Achievement_Categories.xnb",
                    Some(frame),
                    WHITE,
                );
                self.small(tab.sub(40, 0, tab.w - 45, 48), category.label(), color);
            } else {
                self.label(tab, "All", color);
            }
        }
        self.label(
            a.sub(a.w - 119, 0, 119, 48),
            &format!("{:.1}%", state.completion_percent()),
            GOLD,
        );
        let defs = state.filtered_defs();
        let visible = state.visible_count.min(6);
        let stride = 456 / visible.max(1) as i32;
        self.scroll(
            a.sub(a.w - 14, 60, 14, 450),
            state.scroll_offset,
            visible,
            defs.len(),
        );
        if defs.is_empty() {
            self.label(a.band(103, 80), "No matching achievements", PALE);
        }
        for (slot, def) in defs
            .iter()
            .skip(state.scroll_offset)
            .take(visible)
            .enumerate()
        {
            let row = a.sub(0, 60 + slot as i32 * stride, a.w - 25, stride - 4);
            let color = self.control(
                row,
                Hit::AchievementRow(state.scroll_offset + slot),
                state.selected_id == Some(def.id),
            );
            let progress = state.progress_of(def.id);
            let index = i32::from(def.icon_index);
            let icon = row.sub(5, (row.h - 72) / 2, 72, 72);
            let src = Rect::new(
                index % 16 * 66,
                (index / 16 + if progress.unlocked { 0 } else { 9 }) * 66,
                64,
                64,
            );
            self.sprite(icon.inset(4), "UI/Achievements.xnb", Some(src), WHITE);
            self.icon(icon, "UI/Achievement_Borders.xnb");
            self.label(
                row.sub(83, 4, row.w - 286, 30),
                def.title,
                if progress.unlocked { GOLD } else { color },
            );
            let ratio = if progress.unlocked {
                1.
            } else {
                progress.current as f32 / def.target_progress.max(1) as f32
            };
            self.small(
                row.sub(row.w - 192, 4, 182, 29),
                &format!("{} / {}", progress.current, def.target_progress),
                PALE,
            );
            self.small(row.sub(84, 32, row.w - 98, 25), def.description, WHITE);
            self.progress(row.sub(91, 58, row.w - 110, 9), ratio);
        }
        self.footer(&[("Back", Hit::Back)]);
    }

    fn bestiary(&mut self, state: &BestiaryUiState) {
        use BestiaryFilter::*;
        use BestiarySort::*;
        let a = self.frame("Bestiary", 1120);
        let search = a.sub(0, 0, 364, 44);
        self.control(search, Hit::BestiarySearch, false);
        self.icon(search.sub(13, 9, 26, 26), "UI/Bestiary/Button_Search.xnb");
        self.label(
            search.sub(48, 0, 300, 44),
            if state.search_query.is_empty() {
                "Search"
            } else {
                &state.search_query
            },
            PALE,
        );
        self.label(
            a.sub(380, 0, 350, 44),
            &format!(
                "{} / {}    ({:.1}%)",
                state.unlocked_count(),
                state.entries.len(),
                state.completion_percent()
            ),
            GOLD,
        );
        self.progress(a.sub(762, 14, 300, 16), state.completion_percent() / 100.);
        for (i, (sort, name)) in [
            (BestiaryId, "Number"),
            (Alphabetical, "Name"),
            (Rarity, "Rarity"),
            (Attack, "Attack"),
            (Defense, "Defense"),
            (MaxLife, "Life"),
            (Coins, "Coins"),
            (Kills, "Kills"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = state.sort_by == sort;
            let tab = a.band(51, 38).col(i, 8, 4);
            let arrow = if !selected {
                ""
            } else if state.sort_ascending {
                " +"
            } else {
                " -"
            };
            self.button(
                tab,
                Hit::BestiarySort(sort),
                &format!("{name}{arrow}"),
                selected,
            );
        }
        for (i, f) in [
            All,
            Surface,
            Underground,
            Cavern,
            Forest,
            Snow,
            Desert,
            Jungle,
            Ocean,
            Corruption,
            Crimson,
            Hallow,
            Underworld,
            Dungeon,
            Temple,
            Bosses,
            TownNpcs,
            Critters,
            Events,
            Hardmode,
        ]
        .into_iter()
        .enumerate()
        {
            let b = a.band(94 + 35 * (i / 10) as i32, 33).col(i % 10, 10, 3);
            let selected =
                state.active_filters.contains(&f) || (f == All && state.active_filters.is_empty());
            let color = self.control(b, Hit::BestiaryFilter(f), selected);
            self.small(b.inset(3), &filter_label(f), color);
        }
        let grid = a.sub(0, 170, 490, 350);
        let visible = state.visible_slice();
        if visible.is_empty() {
            self.label(grid, "No matching entries", PALE);
        }
        for (slot, &index) in visible.iter().take(35).enumerate() {
            let card = &state.entries[index];
            let b = grid.sub(slot as i32 % 7 * 70, slot as i32 / 7 * 70, 68, 68);
            let selected = state.selected_npc_id == Some(card.npc_id);
            let hover = self.target(b, Hit::BestiaryCard(slot));
            if !self.icon(b, "UI/Bestiary/Slot_Back.xnb") {
                self.panel(b, DARK, EDGE);
            }
            let locked = card.unlock_tier() == BestiaryUnlockTier::Locked;
            let dst = self.rect(b.sub(6, 4, 56, 47));
            if let Some(p) = &mut self.paint
                && let Ok(img) = p.cache.npc(card.npc_id)
            {
                blit(
                    p.dst,
                    img,
                    portrait_frame(img, card.npc_id),
                    dst,
                    if locked { Color::BLACK } else { WHITE },
                );
            } else {
                self.small(b.band(11, 32), card.display_name(), WHITE);
            }
            self.icon(b, "UI/Bestiary/Slot_Front.xnb");
            if selected || hover {
                let tint = if hover { GOLD } else { PALE };
                if !self.sprite(b, "UI/Bestiary/Slot_Selection.xnb", None, tint) {
                    self.fill(b.band(1, 3), tint);
                }
            }
            if !locked {
                let count = i32::from(card.rarity_stars.min(5));
                for k in 0..count {
                    self.icon(
                        b.sub(34 - 6 * count + k * 12, 50, 12, 12),
                        "UI/Bestiary/Icon_Rank_Light.xnb",
                    );
                }
            }
        }
        let detail = a.sub(503, 171, a.w - 503, 345);
        self.panel(detail, DARK, EDGE);
        self.footer(&[("Close", Hit::BestiaryClose)]);
        let Some(card) = state.selected_card() else {
            self.label(detail, "Select an entry", PALE);
            return;
        };
        self.text(
            detail.band(6, 42),
            card.display_name(),
            MouseText,
            39.,
            GOLD,
        );
        if card.unlock_tier() == BestiaryUnlockTier::Locked {
            self.icon(detail.band(112, 64), "UI/Bestiary/Icon_Locked.xnb");
            return;
        }
        let tags = card
            .filters
            .iter()
            .copied()
            .map(filter_label)
            .collect::<Vec<_>>()
            .join("  /  ");
        self.small(detail.band(49, 28), &tags, PALE);
        if card.unlock_tier() < BestiaryUnlockTier::BasicStats {
            return;
        }
        self.paragraph(detail.sub(15, 79, detail.w - 30, 78), &card.description, 3);
        for (i, value) in [
            format!("HP {}", card.max_life),
            format!("ATK {}", card.damage),
            format!("DEF {}", card.defense),
            format!("KB {}", percent(card.kb_resist)),
        ]
        .iter()
        .enumerate()
        {
            let b = detail.inset(9).band(149, 34).col(i, 4, 6);
            self.panel(b, BLUE, EDGE);
            self.small(b, value, WHITE);
        }
        self.label(detail.band(195, 30), "Drops", GOLD);
        let drops = card.visible_drops();
        if drops.is_empty() {
            self.small(
                detail.band(245, 36),
                if card.unlock_tier() < BestiaryUnlockTier::DropsKnown {
                    "???"
                } else {
                    "None"
                },
                PALE,
            );
        }
        for (i, (id, name, chance)) in drops.into_iter().take(6).enumerate() {
            let line = detail
                .inset(10)
                .band(217 + 35 * (i / 2) as i32, 34)
                .col(i % 2, 2, 8);
            self.item(line.sub(0, 0, 32, 32), id);
            self.small(line.sub(34, 0, line.w - 112, 34), name, WHITE);
            self.small(
                line.sub(line.w - 78, 0, 78, 34),
                &chance.map_or_else(|| "?".into(), |x| format!("{x:.2}%")),
                GREEN,
            );
        }
    }

    fn journey(&mut self, j: &JourneyPowersUiState) {
        use JourneyTab::*;
        let a = self.frame("Journey Powers", 960);
        for (i, (tab, frame)) in [
            (Research, 1),
            (Duplication, 0),
            (Time, 2),
            (Weather, 3),
            (Personal, 4),
        ]
        .into_iter()
        .enumerate()
        {
            let b = a.sub(0, 104 * i as i32, 202, 98);
            let tint = self.control(b, Hit::JourneyTab(tab), tab == j.active_tab);
            self.sprite(
                b.band(8, 48),
                "UI/Creative/Infinite_Powers.xnb",
                Some(Rect::new(frame * 36, 0, 34, 34)),
                WHITE,
            );
            self.label(b.band(56, 34), &format!("{tab:?}"), tint);
        }
        let pane = a.sub(215, 0, a.w - 215, a.h);
        self.panel(pane, DARK, EDGE);
        let b = pane.inset(17);
        match j.active_tab {
            Research => {
                let slot = &j.research_slot;
                self.text(b.band(5, 52), "Research", MouseText, 45., GOLD);
                let socket = b.band(70, 152).center(164, 152);
                if !self.icon(socket, "UI/Creative/Research_Slots.xnb") {
                    self.panel(socket, BLUE, EDGE);
                }
                if let Some(id) = slot.item_id {
                    self.item(socket.center(68, 68), id);
                    self.small(
                        socket.sub(94, 96, 55, 28),
                        &slot.stack_in_slot.to_string(),
                        WHITE,
                    );
                }
                self.label(
                    b.band(235, 40),
                    if slot.item_id.is_some() {
                        &slot.item_name
                    } else {
                        "Place an item in the research slot"
                    },
                    WHITE,
                );
                self.progress(b.band(301, 18).center(490, 18), slot.progress_ratio());
                self.label(
                    b.band(332, 40),
                    &format!("{} / {}", slot.sacrificed_so_far, slot.required_total),
                    PALE,
                );
                self.button(
                    b.band(395, 64).center(300, 64),
                    Hit::JourneyResearchSacrifice,
                    "Sacrifice",
                    j.can_sacrifice(),
                );
            }
            Duplication => self.duplication(b, j),
            Time => {
                self.button(
                    b.band(18, 70),
                    Hit::JourneyTimeFreeze,
                    if j.time_frozen {
                        "Resume Time"
                    } else {
                        "Freeze Time"
                    },
                    j.time_frozen,
                );
                self.label(b.band(132, 40), "Set Time", PALE);
                for (i, v) in [
                    TimePreset::Dawn,
                    TimePreset::Noon,
                    TimePreset::Dusk,
                    TimePreset::Midnight,
                ]
                .into_iter()
                .enumerate()
                {
                    self.button(
                        b.band(182, 68).col(i, 4, 8),
                        Hit::JourneyTimePreset(v),
                        &format!("{v:?}"),
                        j.last_preset == Some(v),
                    );
                }
                self.label(b.band(304, 40), "Time Speed", PALE);
                for (i, v) in TimeRate::ALL.into_iter().enumerate() {
                    self.button(
                        b.band(352, 68).col(i, 5, 8),
                        Hit::JourneyTimeRate(v),
                        &format!("{}x", v.multiplier()),
                        j.time_rate == v,
                    );
                }
            }
            Weather => {
                self.power_toggle(b.band(12, 69), "Freeze Wind", 3, j.wind_frozen);
                self.power_slider(
                    b.band(105, 66),
                    "Wind",
                    0,
                    (j.wind_speed + 1.) / 2.,
                    percent(j.wind_speed),
                );
                self.power_toggle(b.band(267, 69), "Freeze Rain", 4, j.rain_frozen);
                self.power_slider(
                    b.band(360, 66),
                    "Rain",
                    1,
                    j.rain_intensity,
                    percent(j.rain_intensity),
                );
            }
            Personal => {
                self.power_toggle(b.band(8, 64), "Godmode", 0, j.godmode);
                self.power_toggle(
                    b.band(103, 64),
                    "Increased Placement Range",
                    1,
                    j.placement_range_boost,
                );
                self.power_slider(
                    b.band(198, 64),
                    "Spawn Rate",
                    2,
                    j.spawn_rate / 10.,
                    format!("{:.2}x", j.spawn_rate),
                );
                self.power_toggle(
                    b.band(293, 64),
                    "Disable Infection Spread",
                    2,
                    j.infection_spread_disabled,
                );
                self.power_slider(
                    b.band(388, 64),
                    "Difficulty",
                    3,
                    (j.difficulty_slider - 0.5) / 2.5,
                    format!("{:.2}x", j.difficulty_slider),
                );
            }
        }
        self.footer(&[("Close", Hit::JourneyClose)]);
    }

    fn power_toggle(&mut self, a: Area, name: &str, kind: u8, on: bool) {
        self.label(a.sub(0, 0, 391, a.h), name, WHITE);
        self.toggle(a.sub(404, 0, a.w - 404, a.h), Hit::JourneyToggle(kind), on);
    }
    fn power_slider(&mut self, a: Area, name: &str, kind: u8, v: f32, label: String) {
        self.label(a.sub(0, 0, 144, a.h), name, WHITE);
        self.slider(
            a.sub(151, 0, a.w - 253, a.h),
            v,
            |value| Hit::JourneySlider { kind, value },
            |t| volume_bar(t, v),
        );
        self.small(a.sub(a.w - 97, 0, 97, a.h), &label, PALE);
    }

    fn duplication(&mut self, b: Area, j: &JourneyPowersUiState) {
        use DuplicationCategory::*;
        self.field(b.band(0, 45), Hit::JourneySearch, "Search", &j.search_query);
        let mut caption = format!("{:?}", j.dup_category);
        for (i, (category, icon)) in [
            (All, 0),
            (Weapons, 1),
            (Armor, 2),
            (Vanity, 3),
            (Blocks, 4),
            (Furniture, 5),
            (Accessories, 6),
            (Consumables, 7),
            (Materials, 8),
            (Misc, 9),
        ]
        .into_iter()
        .enumerate()
        {
            let a = b.band(53, 53).col(i, 10, 6);
            self.control(
                a,
                Hit::JourneyCategory(category),
                category == j.dup_category,
            );
            if self.over(a) {
                caption = format!("{category:?}");
            }
            if !self.sprite(
                a.inset(8),
                "UI/Creative/Infinite_Icons.xnb",
                Some(Rect::new(icon * 30, 0, 28, 28)),
                WHITE,
            ) {
                self.small(a, &format!("{category:?}"), WHITE);
            }
        }
        let items = j.filtered_duplication_items();
        let first = j.scroll_row.saturating_mul(j.columns);
        let grid = b.sub(68, 143, 535, 335);
        self.scroll(b.sub(b.w - 20, 148, 15, 321), first, 35, items.len());
        if items.is_empty() {
            self.label(grid, "No researched items", PALE);
        }
        for (i, item) in items.iter().skip(first).take(35).enumerate() {
            let a = grid.band(67 * (i / 7) as i32, 63).col(i % 7, 7, 7);
            self.control(a, Hit::JourneyDuplicateItem(item.item_id), false);
            self.item(a.inset(9), item.item_id);
            if self.over(a) {
                caption.clone_from(&item.name);
            }
        }
        self.small(b.band(108, 32), &caption, GOLD);
    }

    fn workshop(&mut self, m: &MenuController, mods: Option<&WorkshopView>) {
        let a = self.frame("Workshop / Native Mods", 1120);
        for (i, (tab, name)) in [
            (WorkshopTab::ResourcePacks, "Resource Packs"),
            (WorkshopTab::ModPacks, "Native Mods"),
        ]
        .into_iter()
        .enumerate()
        {
            self.button(
                a.sub(0, 0, 535, 50).col(i, 2, 10),
                Hit::WorkshopTab(tab),
                name,
                m.workshop.tab == tab,
            );
        }
        let badge = a.sub(550, 0, 530, 50);
        self.panel(badge, DARK, EDGE);
        self.label(badge.sub(6, 0, 365, 50), "Native Wasm Mod Engine", WHITE);
        let active = mods.map_or(0, |v| v.wasm_active);
        self.small(
            badge.sub(376, 0, 146, 50),
            &format!("{active} active"),
            if active > 0 { GREEN } else { PALE },
        );
        let packs = m.workshop.packs();
        if m.workshop.tab == WorkshopTab::ResourcePacks {
            let first = m
                .selection
                .saturating_sub(8)
                .min(packs.len().saturating_sub(7));
            self.scroll(a.sub(a.w - 16, 72, 16, 436), first, 7, packs.len());
            if packs.is_empty() {
                self.label(a, "No resource packs installed", PALE);
            }
            for (i, pack) in packs.iter().enumerate().skip(first).take(7) {
                let b = a.sub(0, 72 + 63 * (i - first) as i32, a.w - 25, 57);
                let color = self.control(b, Hit::WorkshopTogglePack(i), pack.enabled);
                self.label(b.sub(10, 0, b.w - 190, b.h), &pack.name, color);
                self.label(
                    b.sub(b.w - 172, 0, 163, b.h),
                    if pack.enabled { "Enabled" } else { "Disabled" },
                    PALE,
                );
            }
        } else {
            self.small(
                a.sub(0, 53, 535, 45),
                "Place .trmod files or mod folders in Mods/",
                PALE,
            );
            let message = a.sub(550, 53, 530, 45);
            if let Some(error) = mods.and_then(|v| v.error.as_deref()) {
                self.small(message, error, Color::rgb(255, 165, 145));
            } else if let Some(view) = mods.filter(|v| !v.status.is_empty()) {
                self.small(message, &view.status, GREEN);
            } else {
                self.small(message, "Load order runs from top to bottom", PALE);
            }
            if packs.is_empty() {
                self.label(a, "No native mods installed", PALE);
            }
            let first = m
                .selection
                .saturating_sub(MOD_ROWS + 1)
                .min(packs.len().saturating_sub(MOD_ROWS));
            self.scroll(a.sub(1064, 104, 16, 406), first, MOD_ROWS, packs.len());
            for (i, pack) in packs.iter().enumerate().skip(first).take(MOD_ROWS) {
                let b = a.sub(0, 104 + 103 * (i - first) as i32, 1054, 97);
                self.panel(b, DARK, if m.selection == i + 2 { GOLD } else { EDGE });
                self.fill(b.sub(5, 6, 5, 85), if pack.enabled { GREEN } else { PALE });
                self.label(
                    b.sub(16, 4, 459, 34),
                    &pack.name,
                    if pack.enabled { GOLD } else { WHITE },
                );
                if let Some(row) = mods.and_then(|v| v.rows.get(i)) {
                    self.small(b.sub(477, 4, 299, 34), &row.author, PALE);
                    self.small(b.sub(16, 36, 760, 28), &row.description, WHITE);
                    self.small(b.sub(16, 64, 760, 28), &row.contents, PALE);
                }
                self.button(
                    b.sub(786, 17, 125, 63),
                    Hit::WorkshopTogglePack(i),
                    if pack.enabled { "Disable" } else { "Enable" },
                    pack.enabled,
                );
                for (y, delta, label, allowed) in [
                    (4, -1, "Move Up", i > 0),
                    (50, 1, "Move Down", i + 1 < packs.len()),
                ] {
                    let button = b.sub(918, y, 130, 43);
                    let color = if allowed {
                        self.control(button, Hit::WorkshopMovePack { index: i, delta }, false)
                    } else {
                        Color::rgb(124, 139, 180)
                    };
                    self.small(button.inset(3), label, color);
                }
            }
        }
        self.footer(&[("Back", Hit::Back), ("Reload Mods", Hit::WorkshopReload)]);
    }

    fn credits(&mut self, m: &MenuController) {
        let a = self.frame("Credits", 800);
        self.icon(a.band(15, 121), "Logo.xnb");
        let lines = [
            "Terraria",
            "Re-Logic",
            "Version 1.4.6.2",
            "Rust compatibility project",
            "Contributors and testers",
            "Thank you for playing!",
        ];
        for (i, line) in lines.into_iter().enumerate() {
            let y = (i as i32 * 59 - (m.credits_offset % 413) as i32).rem_euclid(413);
            if y < 354 {
                self.text(
                    a.band(154 + y, 50),
                    line,
                    MouseText,
                    37.,
                    if i % 2 == 0 { GOLD } else { WHITE },
                );
            }
        }
        self.footer(&[("Back", Hit::Back)]);
    }

    fn onboarding(&mut self, m: &MenuController) {
        let a = self.frame("Game Content", 812);
        self.icon(a.band(15, 119), "Logo.xnb");
        self.paragraph(
            a.sub(45, 153, a.w - 90, 156),
            ContentOnboarding::INSTRUCTIONS,
            4,
        );
        self.panel(a.band(351, 96), DARK, EDGE);
        let path = m
            .onboarding
            .selected_path
            .as_deref()
            .map(|p| p.to_string_lossy());
        self.label(
            a.sub(15, 365, a.w - 30, 66),
            path.as_deref().unwrap_or("No folder selected"),
            PALE,
        );
        self.footer(&[("Continue", Hit::ContentOnboardingContinue)]);
    }
}

fn portrait_frame(img: &RgbaImage, id: u16) -> Rect {
    let known_frames: u8 = match id {
        24 => 10,
        38 | 54 | 633 => 25,
        45 => 3,
        62 | 327 => 2,
        74 => 5,
        82 | 245 => 4,
        110 | 125 | 126 | 127 => 6,
        120 => 15,
        266 | 344 | 370 => 8,
        369 => 23,
        439 | 636 => 12,
        657 => 16,
        668 => 24,
        _ => tr_core::NpcId::new(id)
            .map(|id| tr_sim::npc_frames::npc_frame_spec(id).frame_count)
            .unwrap_or(1),
    };
    let frames = u32::from(known_frames.max(1));
    let mut h = (img.height / frames).max(1);
    if frames == 1 && img.width > 0 && img.height > img.width.saturating_mul(2) {
        let estimated = (img.height / img.width).max(2);
        h = (img.height / estimated).max(1);
    }
    Rect::new(0, 0, img.width, h)
}

fn difficulty_color(d: Difficulty) -> Color {
    match d {
        Difficulty::Journey => Color::rgb(255, 151, 233),
        Difficulty::Classic => WHITE,
        Difficulty::Expert | Difficulty::Mediumcore => Color::rgb(255, 165, 75),
        Difficulty::Master | Difficulty::Hardcore => Color::rgb(255, 99, 99),
    }
}

fn filter_label(filter: BestiaryFilter) -> String {
    if filter == BestiaryFilter::TownNpcs {
        "Town NPCs".into()
    } else {
        format!("{filter:?}")
    }
}

fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.)
}
fn volume_bar(t: f32, v: f32) -> Color {
    if t <= v {
        Color::rgb(103, 217, 255)
    } else {
        Color::rgb(80, 97, 156)
    }
}

enum Setting {
    Toggle(bool),
    Choice(String),
    Slider(f32, String),
}

// Stable row numbers within each tab. Only the track produces a slider hit.
fn settings_rows(tab: SettingsTab, s: &Settings) -> Vec<(&'static str, Setting)> {
    use Setting::*;
    use settings::*;
    let unit = |v| Slider(v, percent(v));
    let g = s.graphics;
    let c = s.controls;
    let a = s.audio;
    match tab {
        SettingsTab::General => vec![
            ("Autosave", Toggle(s.autosave)),
            ("Autopause", Toggle(s.autopause)),
            ("Map", Toggle(s.map_enabled)),
            ("Placement Preview", Toggle(s.placement_preview)),
            ("Smart Cursor", Toggle(s.smart_cursor_toggle)),
            ("Language", Choice(s.language.clone())),
        ],
        SettingsTab::Interface => vec![
            (
                "UI Scale",
                Slider(
                    (s.ui_scale - MIN_UI_SCALE) / (MAX_UI_SCALE - MIN_UI_SCALE),
                    percent(s.ui_scale),
                ),
            ),
            ("Parallax", unit(s.parallax_percent as f32 / 100.)),
            (
                "Resource Bars",
                Choice(format!("{:?}", s.resource_bar_style)),
            ),
            ("Touch Opacity", unit(s.touch_opacity)),
        ],
        SettingsTab::Video => vec![
            ("Fullscreen", Toggle(g.fullscreen)),
            ("Resolution", Choice(format!("{} x {}", g.width, g.height))),
            ("VSync", Toggle(g.vsync)),
            ("Frame Skip", Toggle(s.frame_skip)),
            ("Backgrounds", Toggle(s.backgrounds_enabled)),
            ("Lighting", Choice(format!("{:?}", s.lighting_mode))),
            (
                "Frame Limit",
                Slider(
                    (g.frame_rate_limit as f32 - MIN_FRAME_RATE_LIMIT as f32)
                        / (MAX_FRAME_RATE_LIMIT - MIN_FRAME_RATE_LIMIT) as f32,
                    g.frame_rate_limit.to_string(),
                ),
            ),
            (
                "Render Scale",
                Slider(
                    (g.render_scale - MIN_RENDER_SCALE) / (MAX_RENDER_SCALE - MIN_RENDER_SCALE),
                    percent(g.render_scale),
                ),
            ),
        ],
        SettingsTab::Volume => vec![
            ("Master", unit(a.master_volume)),
            ("Music", unit(a.music_volume)),
            ("Sound", unit(a.sound_volume)),
            ("Ambient", unit(a.ambient_volume)),
            ("Mute", Toggle(a.muted)),
        ],
        SettingsTab::Cursor => [
            "Red",
            "Green",
            "Blue",
            "Border Red",
            "Border Green",
            "Border Blue",
        ]
        .into_iter()
        .zip([
            s.cursor_color.r,
            s.cursor_color.g,
            s.cursor_color.b,
            s.cursor_border_color.r,
            s.cursor_border_color.g,
            s.cursor_border_color.b,
        ])
        .map(|(name, v)| (name, Slider(v as f32 / 255., v.to_string())))
        .collect(),
        SettingsTab::Controls => vec![
            ("Input", Choice(format!("{:?}", s.input_mode))),
            (
                "Mouse Sensitivity",
                Slider(
                    (c.mouse_sensitivity - MIN_MOUSE_SENSITIVITY)
                        / (MAX_MOUSE_SENSITIVITY - MIN_MOUSE_SENSITIVITY),
                    format!("{:.2}x", c.mouse_sensitivity),
                ),
            ),
            (
                "Deadzone",
                Slider(c.deadzone / MAX_CONTROL_DEADZONE, percent(c.deadzone)),
            ),
            ("Auto Fire", Toggle(c.auto_fire)),
            ("Aim Assist", Toggle(c.aim_assist)),
            ("Haptic Feedback", Toggle(c.haptic_feedback)),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_ui::journey_ui::{DuplicationEntry, ResearchSlotState};
    use tr_ui::menus::{CharacterSummary, WorkshopPack};

    const SIZES: [(u32, u32); 2] = [(1280, 720), (960, 540)];

    #[derive(Default)]
    struct Fixture {
        menu: MenuController,
        achievements: AchievementsUiState,
        settings: Settings,
        bestiary: BestiaryUiState,
        journey: JourneyPowersUiState,
    }

    impl Fixture {
        fn populated() -> Self {
            let mut menu = MenuController::with_content_available(true);
            menu.characters
                .push(CharacterSummary::new("Ada", Difficulty::Journey));
            menu.world_create.name = "Synthetic World".into();
            menu.world_create.seed = "12345".into();
            menu.worlds.push(menu.world_create.to_summary().unwrap());
            menu.workshop.resource_packs.push(WorkshopPack {
                name: "Pack".into(),
                enabled: true,
            });
            menu.world_gen.update(0.46, "Growing trees...", 0.75);
            menu.world_gen.world_name = "Synthetic World".into();
            let mut bestiary = BestiaryUiState::new_with_vanilla_core();
            bestiary.sync_kills(1, 55);
            bestiary.selected_npc_id = Some(1);
            let mut journey = JourneyPowersUiState::new();
            journey.unlocked_items.push(DuplicationEntry::new(
                8,
                "Torch",
                999,
                DuplicationCategory::Furniture,
            ));
            journey.research_slot = ResearchSlotState {
                item_id: Some(8),
                item_name: "Torch".into(),
                stack_in_slot: 10,
                sacrificed_so_far: 3,
                required_total: 100,
            };
            Self {
                menu,
                bestiary,
                journey,
                ..Default::default()
            }
        }

        fn ctx(&self) -> ScreenRenderContext<'_> {
            ScreenRenderContext {
                menu: &self.menu,
                settings: &self.settings,
                achievements: &self.achievements,
                bestiary: &self.bestiary,
                journey: &self.journey,
                pointer: Vec2::new(-1., -1.),
                tick: 53,
            }
        }
    }

    fn render(f: &Fixture, cache: &mut TextureCache, w: u32, h: u32) -> RgbaImage {
        let mut im = RgbaImage::new(w, h);
        render_screen(&mut im, cache, &f.ctx());
        assert!(
            im.pixels.chunks_exact(4).any(|p| p[3] != 0),
            "{:?}",
            f.menu.screen
        );
        im
    }

    #[test]
    fn all_screens_and_tabs_render_at_desktop_and_mobile_sizes() {
        use AppScreen::*;
        let mut cache = TextureCache::new("missing-synthetic-content");
        for (w, h) in SIZES {
            let mut f = Fixture::populated();
            for s in [
                Title,
                MainMenu,
                CharacterSelect,
                CharacterCreate,
                PlayerSelect,
                PlayerCreate,
                WorldSelect,
                WorldCreate,
                WorldGenProgress,
                MultiplayerMenu,
                MultiplayerConnect,
                Achievements,
                Workshop,
                Credits,
                ContentOnboarding,
                Pause,
            ] {
                f.menu.screen = s;
                render(&f, &mut cache, w, h);
            }
            f.menu.screen = Settings;
            f.menu.settings_return = Pause;
            for tab in SettingsTab::ALL {
                f.menu.settings_tab = tab;
                render(&f, &mut cache, w, h);
            }
            f.menu.screen = InGame;
            let mut world = RgbaImage::new(w, h);
            render_screen(&mut world, &mut cache, &f.ctx());
            assert!(world.pixels.iter().all(|&x| x == 0));
            f.bestiary.open = true;
            render(&f, &mut cache, w, h);
            f.bestiary.open = false;
            f.journey.open = true;
            for tab in [
                JourneyTab::Research,
                JourneyTab::Duplication,
                JourneyTab::Time,
                JourneyTab::Weather,
                JourneyTab::Personal,
            ] {
                f.journey.active_tab = tab;
                render(&f, &mut cache, w, h);
            }
        }
    }

    #[test]
    fn pointer_hits_change_the_painted_control_at_both_scales() {
        use AppScreen::*;
        let mut cache = TextureCache::new("missing-synthetic-content");
        for (w, h) in SIZES {
            let mut f = Fixture::populated();
            for (screen, x, y, hit) in [
                (
                    MainMenu,
                    640,
                    331,
                    Hit::MainMenuOption(MainMenuOption::Multiplayer),
                ),
                (CharacterSelect, 372, 195, Hit::CharacterPlay(0)),
                (CharacterCreate, 490, 258, Hit::CharCreateGender),
                (WorldSelect, 480, 195, Hit::WorldCopySeed(0)),
                (
                    WorldCreate,
                    360,
                    287,
                    Hit::WorldCreateSize(WorldSize::Small),
                ),
                (Settings, 710, 124, Hit::SettingsTab(SettingsTab::Volume)),
                (Achievements, 610, 194, Hit::AchievementRow(0)),
                (InGame, 134, 301, Hit::BestiaryCard(0)),
                (InGame, 300, 355, Hit::JourneyTab(JourneyTab::Time)),
            ] {
                f.menu.screen = screen;
                f.bestiary.open = matches!(hit, Hit::BestiaryCard(_));
                f.journey.open = matches!(hit, Hit::JourneyTab(_));
                let p = Vec2::new((x * w / 1280) as f32, (y * h / 720) as f32);
                let mut ctx = f.ctx();
                assert_eq!(hit_test_screen(w, h, &ctx, p), Some(hit));
                let original = render(&f, &mut cache, w, h);
                let mut hovered = RgbaImage::new(w, h);
                ctx.pointer = p;
                render_screen(&mut hovered, &mut cache, &ctx);
                let changed = original
                    .pixels
                    .chunks_exact(4)
                    .zip(hovered.pixels.chunks_exact(4))
                    .enumerate()
                    .any(|(i, (a, b))| {
                        let i = i as u32;
                        (i % w).abs_diff(p.x as u32) < 76
                            && (i / w).abs_diff(p.y as u32) < 40
                            && a != b
                    });
                assert!(changed, "{hit:?} at {w}x{h}");
            }
        }
    }

    #[test]
    fn scroll_offsets_filters_slider_endpoints_and_modal_priority() {
        let mut f = Fixture::populated();
        let at =
            |f: &Fixture, x: f32, y: f32| hit_test_screen(1280, 720, &f.ctx(), Vec2::new(x, y));
        f.menu.screen = AppScreen::CharacterSelect;
        f.menu.characters.resize(10, f.menu.characters[0].clone());
        f.menu.selection = 9;
        assert_eq!(at(&f, 348., 174.), Some(Hit::CharacterPlay(6)));
        assert_eq!(at(&f, 396., 174.), None);
        assert_eq!(at(&f, 372., 585.), Some(Hit::CharacterPlay(9)));
        f.menu.screen = AppScreen::CharacterCreate;
        for (x, value) in [(377., 0.), (957., 1.)] {
            assert_eq!(
                at(&f, x, 450.),
                Some(Hit::CharCreateSlider { channel: 0, value })
            );
        }
        f.menu.screen = AppScreen::Settings;
        f.menu.settings_tab = SettingsTab::Volume;
        assert_eq!(
            at(&f, 596., 193.),
            Some(Hit::SettingsSlider { row: 0, value: 0. })
        );
        f.achievements.open = true;
        f.achievements.scroll_offset = 2;
        assert_eq!(at(&f, 610., 194.), Some(Hit::AchievementRow(2)));
        f.journey.open = true;
        f.journey.active_tab = JourneyTab::Duplication;
        assert_eq!(at(&f, 535., 288.), Some(Hit::JourneyDuplicateItem(8)));
        f.bestiary.open = true;
        assert_eq!(at(&f, 640., 675.), Some(Hit::BestiaryClose));
        assert_eq!(at(&f, f32::NAN, 5.), None);
        assert_eq!(at(&f, 1280., 720.), None);
    }
}
