//! Heads-up display and status indicators.
//!
//! [`HudModel`] is a presentation-only snapshot of player vitals and overlay
//! widgets. The application updates it from authoritative simulation state;
//! this module performs no gameplay simulation.

use tr_core::{BuffId, IVec2, ItemId};

/// Number of hotbar slots shown by the HUD.
pub const MAX_HOTBAR_SLOTS: usize = 10;
/// Life represented by one red or golden heart.
pub const LIFE_PER_HEART: u32 = 20;
/// Classic (red heart) life cap before golden life-fruit hearts appear.
pub const CLASSIC_LIFE_CAP: u32 = 400;
/// Maximum life including golden life-fruit hearts.
pub const MAX_LIFE_CAP: u32 = 500;
/// Maximum number of golden hearts displayed.
pub const MAX_GOLDEN_HEARTS: u32 = (MAX_LIFE_CAP - CLASSIC_LIFE_CAP) / LIFE_PER_HEART;
/// Maximum number of classic red hearts displayed.
pub const MAX_RED_HEARTS: u32 = CLASSIC_LIFE_CAP / LIFE_PER_HEART;
/// Mana represented by one star.
pub const MANA_PER_STAR: u32 = 20;
/// Maximum number of mana stars displayed.
pub const MAX_MANA_STARS: u32 = 20;
/// Maximum mana represented by the star bar.
pub const MAX_MANA_CAP: u32 = MANA_PER_STAR * MAX_MANA_STARS;
/// Breath represented by one bubble.
pub const BREATH_PER_BUBBLE: u32 = 20;
/// Maximum breath tracked by the bubble bar.
pub const MAX_BREATH_CAP: u32 = 400;

/// Compact description of the heart row for rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeartDisplay {
    /// Total red heart slots including unfilled ones.
    pub red_hearts: u32,
    /// Total golden life-fruit heart slots including unfilled ones.
    pub golden_hearts: u32,
    /// Number of completely filled hearts, ordered red then golden.
    pub full_hearts: u32,
    /// Fill fraction of the next heart after [`Self::full_hearts`], in `0..1`.
    pub partial_fill: f32,
}

/// Compact description of the mana star row for rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StarDisplay {
    /// Total star slots including unfilled ones.
    pub stars: u32,
    /// Number of completely filled stars.
    pub full_stars: u32,
    /// Fill fraction of the next star after [`Self::full_stars`], in `0..1`.
    pub partial_fill: f32,
}

/// One hotbar entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotbarSlot {
    /// Item held in the slot, if any.
    pub item: Option<ItemId>,
    /// Stack size. Zero is treated as empty by rendering.
    pub stack: u32,
    /// Whether the stack is marked as a favorite.
    pub favorite: bool,
}

impl HotbarSlot {
    /// Construct an occupied slot.
    pub const fn new(item: ItemId, stack: u32) -> Self {
        Self {
            item: Some(item),
            stack,
            favorite: false,
        }
    }

    /// Whether the slot has no item or a zero stack.
    pub fn is_empty(&self) -> bool {
        self.item.is_none() || self.stack == 0
    }
}

/// An active buff and its remaining duration in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveBuff {
    /// Buff identifier.
    pub buff: BuffId,
    /// Remaining duration in game ticks.
    pub remaining_ticks: u32,
}

/// Boss health bar presented at the bottom of the HUD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BossBar {
    /// Display name of the boss.
    pub name: String,
    /// Current health, normally clamped to `max_health`.
    pub health: u32,
    /// Maximum health.
    pub max_health: u32,
}

impl BossBar {
    /// Construct a boss bar, clamping current health to the maximum.
    pub fn new(name: impl Into<String>, health: u32, max_health: u32) -> Self {
        Self {
            name: name.into(),
            health: health.min(max_health),
            max_health,
        }
    }

    /// Remaining health fraction in `0..=1`. Returns zero for zero maximum.
    pub fn fraction(&self) -> f32 {
        if self.max_health == 0 {
            0.0
        } else {
            self.health.min(self.max_health) as f32 / self.max_health as f32
        }
    }
}

/// Optional debug overlay contents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugOverlay {
    /// Whether the overlay should be drawn.
    pub visible: bool,
    /// Frames per second reported by the shell.
    pub fps: u32,
    /// Simulation tick last rendered.
    pub tick: u64,
    /// Player tile position.
    pub position: IVec2,
    /// Extra free-form diagnostic line.
    pub detail: Option<String>,
}

/// A timed event or invasion, independent of the boss health bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventBar {
    pub title: String,
    pub progress: f32,
    pub wave: Option<u8>,
    pub points: Option<u32>,
    pub icon_id: u16,
}

impl EventBar {
    pub fn new(title: impl Into<String>, progress: f32, icon_id: u16) -> Self {
        let mut bar = Self {
            title: title.into(),
            icon_id,
            ..Self::default()
        };
        bar.set_progress(progress);
        bar
    }

    pub fn set_progress(&mut self, progress: f32) {
        self.progress = if progress.is_nan() {
            0.0
        } else {
            progress.clamp(0.0, 1.0)
        };
    }
}

/// Display order and localized text come from the shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoAccessoryRow {
    pub icon_id: u8,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveHudExtras {
    pub event_bar: Option<EventBar>,
    pub info_rows: Vec<InfoAccessoryRow>,
    pub hotbar_locked: bool,
    pub selected_item_name: String,
    pub resource_style: crate::settings::ResourceBarStyle,
}

/// Presentation state for all HUD widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct HudModel {
    pub extras: ActiveHudExtras,
    /// Current life.
    pub life: u32,
    /// Maximum life, up to [`MAX_LIFE_CAP`].
    pub max_life: u32,
    /// Current mana.
    pub mana: u32,
    /// Maximum mana, up to [`MAX_MANA_CAP`].
    pub max_mana: u32,
    /// Current breath.
    pub breath: u32,
    /// Maximum breath, up to [`MAX_BREATH_CAP`].
    pub max_breath: u32,
    /// Active buffs and their remaining durations.
    pub buffs: Vec<ActiveBuff>,
    /// Ten hotbar slots.
    pub hotbar: [HotbarSlot; MAX_HOTBAR_SLOTS],
    /// Selected hotbar index in `0..MAX_HOTBAR_SLOTS`.
    pub selected_slot: usize,
    /// Active boss bar, if a boss is engaged.
    pub boss_bar: Option<BossBar>,
    /// Contextual status message shown near the hotbar.
    pub status_text: Option<String>,
    /// Debug overlay state.
    pub debug_overlay: DebugOverlay,
}

impl Default for HudModel {
    fn default() -> Self {
        Self {
            extras: ActiveHudExtras::default(),
            life: 100,
            max_life: 100,
            mana: 20,
            max_mana: 20,
            breath: 200,
            max_breath: 200,
            buffs: Vec::new(),
            hotbar: [HotbarSlot::default(); MAX_HOTBAR_SLOTS],
            selected_slot: 0,
            boss_bar: None,
            status_text: None,
            debug_overlay: DebugOverlay::default(),
        }
    }
}

impl HudModel {
    /// Construct the default starting HUD state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set current life, clamping to maximum life.
    pub fn set_life(&mut self, life: u32) {
        self.life = life.min(self.max_life.min(MAX_LIFE_CAP));
    }

    /// Set maximum life, clamping to the supported cap and clamping current life.
    pub fn set_max_life(&mut self, max_life: u32) {
        self.max_life = max_life.min(MAX_LIFE_CAP);
        self.life = self.life.min(self.max_life);
    }

    /// Set maximum life and current life together.
    pub fn set_life_and_max(&mut self, life: u32, max_life: u32) {
        self.set_max_life(max_life);
        self.set_life(life);
    }

    /// Restore life up to maximum, saturating on overflow.
    pub fn heal(&mut self, amount: u32) {
        let max = self.max_life.min(MAX_LIFE_CAP);
        self.life = self.life.saturating_add(amount).min(max);
    }

    /// Remove life, saturating at zero.
    pub fn damage(&mut self, amount: u32) {
        self.life = self.life.saturating_sub(amount);
    }

    /// Current life fraction in `0..=1`.
    pub fn life_fraction(&self) -> f32 {
        fraction(
            self.life.min(self.max_life),
            self.max_life.min(MAX_LIFE_CAP),
        )
    }

    /// Compute red and golden heart slots plus current fill.
    pub fn heart_display(&self) -> HeartDisplay {
        let max_life = self.max_life.min(MAX_LIFE_CAP);
        let life = self.life.min(max_life);
        let red_hearts = max_life.min(CLASSIC_LIFE_CAP).div_ceil(LIFE_PER_HEART);
        let golden_hearts = max_life
            .saturating_sub(CLASSIC_LIFE_CAP)
            .div_ceil(LIFE_PER_HEART)
            .min(MAX_GOLDEN_HEARTS);
        let total_slots = red_hearts + golden_hearts;
        let full_hearts = (life / LIFE_PER_HEART).min(total_slots);
        let remainder = life % LIFE_PER_HEART;
        let partial_fill = if remainder > 0 && full_hearts < total_slots {
            remainder as f32 / LIFE_PER_HEART as f32
        } else {
            0.0
        };
        HeartDisplay {
            red_hearts,
            golden_hearts,
            full_hearts,
            partial_fill,
        }
    }

    /// Set current mana, clamping to maximum mana.
    pub fn set_mana(&mut self, mana: u32) {
        self.mana = mana.min(self.max_mana.min(MAX_MANA_CAP));
    }

    /// Set maximum mana, clamping to the supported cap and clamping current mana.
    pub fn set_max_mana(&mut self, max_mana: u32) {
        self.max_mana = max_mana.min(MAX_MANA_CAP);
        self.mana = self.mana.min(self.max_mana);
    }

    /// Set maximum mana and current mana together.
    pub fn set_mana_and_max(&mut self, mana: u32, max_mana: u32) {
        self.set_max_mana(max_mana);
        self.set_mana(mana);
    }

    /// Restore mana up to maximum, saturating on overflow.
    pub fn restore_mana(&mut self, amount: u32) {
        let max = self.max_mana.min(MAX_MANA_CAP);
        self.mana = self.mana.saturating_add(amount).min(max);
    }

    /// Spend mana, saturating at zero.
    pub fn spend_mana(&mut self, amount: u32) {
        self.mana = self.mana.saturating_sub(amount);
    }

    /// Current mana fraction in `0..=1`.
    pub fn mana_fraction(&self) -> f32 {
        fraction(
            self.mana.min(self.max_mana),
            self.max_mana.min(MAX_MANA_CAP),
        )
    }

    /// Compute star slots plus current fill.
    pub fn mana_display(&self) -> StarDisplay {
        let max_mana = self.max_mana.min(MAX_MANA_CAP);
        let mana = self.mana.min(max_mana);
        let stars = max_mana.div_ceil(MANA_PER_STAR);
        let full_stars = (mana / MANA_PER_STAR).min(stars);
        let remainder = mana % MANA_PER_STAR;
        let partial_fill = if remainder > 0 && full_stars < stars {
            remainder as f32 / MANA_PER_STAR as f32
        } else {
            0.0
        };
        StarDisplay {
            stars,
            full_stars,
            partial_fill,
        }
    }

    /// Set current breath, clamping to maximum breath.
    pub fn set_breath(&mut self, breath: u32) {
        self.breath = breath.min(self.max_breath.min(MAX_BREATH_CAP));
    }

    /// Set maximum breath, clamping to the supported cap and clamping current breath.
    pub fn set_max_breath(&mut self, max_breath: u32) {
        self.max_breath = max_breath.min(MAX_BREATH_CAP);
        self.breath = self.breath.min(self.max_breath);
    }

    /// Current breath fraction in `0..=1`.
    pub fn breath_fraction(&self) -> f32 {
        fraction(
            self.breath.min(self.max_breath),
            self.max_breath.min(MAX_BREATH_CAP),
        )
    }

    /// Number of breath bubbles currently filled, including partial as one.
    pub fn filled_breath_bubbles(&self) -> u32 {
        self.breath.min(self.max_breath).div_ceil(BREATH_PER_BUBBLE)
    }

    /// Apply or refresh a buff. Reapplication never shortens remaining time.
    /// A zero duration removes the buff.
    pub fn apply_buff(&mut self, buff: BuffId, remaining_ticks: u32) {
        if remaining_ticks == 0 {
            self.remove_buff(buff);
            return;
        }
        if let Some(active) = self.buffs.iter_mut().find(|active| active.buff == buff) {
            active.remaining_ticks = active.remaining_ticks.max(remaining_ticks);
        } else {
            self.buffs.push(ActiveBuff {
                buff,
                remaining_ticks,
            });
        }
    }

    /// Remove an active buff. Returns whether it was present.
    pub fn remove_buff(&mut self, buff: BuffId) -> bool {
        let before = self.buffs.len();
        self.buffs.retain(|active| active.buff != buff);
        self.buffs.len() != before
    }

    /// Whether a buff is active.
    pub fn has_buff(&self, buff: BuffId) -> bool {
        self.buffs.iter().any(|active| active.buff == buff)
    }

    /// Remaining ticks for a buff, if active.
    pub fn buff_remaining(&self, buff: BuffId) -> Option<u32> {
        self.buffs
            .iter()
            .find(|active| active.buff == buff)
            .map(|active| active.remaining_ticks)
    }

    /// Advance buff timers by a number of ticks and expire finished buffs.
    pub fn advance_buffs(&mut self, ticks: u32) {
        for active in &mut self.buffs {
            active.remaining_ticks = active.remaining_ticks.saturating_sub(ticks);
        }
        self.buffs.retain(|active| active.remaining_ticks > 0);
    }

    /// The lock suppresses pointer selection while keeping key bindings usable.
    pub fn click_hotbar_slot(&mut self, index: usize) -> bool {
        !self.extras.hotbar_locked && self.select_slot(index)
    }

    /// Select a hotbar slot. Returns false for an out-of-range index.
    pub fn select_slot(&mut self, index: usize) -> bool {
        if index < MAX_HOTBAR_SLOTS {
            if self.selected_slot != index {
                self.extras.selected_item_name.clear();
            }
            self.selected_slot = index;
            true
        } else {
            false
        }
    }

    /// Cycle the selected hotbar slot, wrapping in both directions.
    pub fn cycle_slot(&mut self, delta: i32) {
        let count = MAX_HOTBAR_SLOTS as i32;
        let current = self.selected_slot.min(MAX_HOTBAR_SLOTS - 1) as i32;
        self.select_slot((current + delta % count).rem_euclid(count) as usize);
    }

    /// Set a hotbar slot entry. Returns false for an out-of-range index.
    pub fn set_slot(&mut self, index: usize, slot: HotbarSlot) -> bool {
        if let Some(target) = self.hotbar.get_mut(index) {
            if index == self.selected_slot && (target.item != slot.item || slot.is_empty()) {
                self.extras.selected_item_name.clear();
            }
            *target = slot;
            true
        } else {
            false
        }
    }

    /// Borrow a hotbar slot.
    pub fn hotbar_slot(&self, index: usize) -> Option<&HotbarSlot> {
        self.hotbar.get(index)
    }

    /// Borrow the currently selected hotbar slot.
    pub fn selected_hotbar_slot(&self) -> Option<&HotbarSlot> {
        self.hotbar
            .get(self.selected_slot.min(MAX_HOTBAR_SLOTS - 1))
    }

    pub fn set_event_bar(&mut self, mut bar: EventBar) {
        bar.set_progress(bar.progress);
        self.extras.event_bar = Some(bar);
    }

    pub fn clear_event_bar(&mut self) {
        self.extras.event_bar = None;
    }

    pub fn set_info_rows(&mut self, rows: impl IntoIterator<Item = InfoAccessoryRow>) {
        self.extras.info_rows.clear();
        self.extras.info_rows.extend(rows);
    }

    /// Set or replace the boss bar.
    pub fn set_boss_bar(&mut self, name: impl Into<String>, health: u32, max_health: u32) {
        self.boss_bar = Some(BossBar::new(name, health.min(max_health), max_health));
    }

    /// Clear the boss bar.
    pub fn clear_boss_bar(&mut self) {
        self.boss_bar = None;
    }

    /// Set the status text. Empty text clears it.
    pub fn set_status(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status_text = if text.is_empty() { None } else { Some(text) };
    }

    /// Clear the status text.
    pub fn clear_status(&mut self) {
        self.status_text = None;
    }

    /// Replace the debug overlay state.
    pub fn set_debug_overlay(&mut self, overlay: DebugOverlay) {
        self.debug_overlay = overlay;
    }

    /// Toggle debug overlay visibility.
    pub fn toggle_debug_overlay(&mut self) {
        self.debug_overlay.visible = !self.debug_overlay.visible;
    }

    /// Set debug overlay visibility explicitly.
    pub fn set_debug_visible(&mut self, visible: bool) {
        self.debug_overlay.visible = visible;
    }
}

fn fraction(value: u32, maximum: u32) -> f32 {
    if maximum == 0 {
        0.0
    } else {
        value.min(maximum) as f32 / maximum as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn event_and_information_rows_are_independent_of_boss_status() {
        let mut hud = HudModel::default();
        assert_eq!(hud.extras, ActiveHudExtras::default());
        assert_eq!(
            hud.extras.resource_style,
            crate::settings::Settings::default().resource_bar_style
        );
        hud.set_boss_bar("Sentinel", 1, 2);
        let mut event = EventBar::new("Storm", -0.1, 32);
        assert_close(event.progress, 0.0);
        event.set_progress(f32::NAN);
        assert_close(event.progress, 0.0);
        event.set_progress(0.75);
        assert_close(event.progress, 0.75);
        event.wave = Some(2);
        event.points = Some(80);
        event.progress = 1.1;
        hud.set_event_bar(event);
        let bar = hud.extras.event_bar.as_ref().unwrap();
        assert_close(bar.progress, 1.0);
        assert_eq!((bar.wave, bar.points, bar.icon_id), (Some(2), Some(80), 32));
        let rows = [
            InfoAccessoryRow {
                icon_id: 3,
                label: "Time".into(),
                value: "12:00".into(),
            },
            InfoAccessoryRow {
                icon_id: 1,
                label: "Speed".into(),
                value: "0".into(),
            },
        ];
        hud.set_info_rows(rows.clone());
        hud.clear_event_bar();
        assert!(hud.extras.event_bar.is_none());
        assert!(hud.boss_bar.is_some());
        assert_eq!(hud.extras.info_rows, rows);
        hud.set_info_rows([]);
        assert!(hud.extras.info_rows.is_empty());
    }

    #[test]
    fn hotbar_lock_and_item_name_follow_selection() {
        let mut hud = HudModel::new();
        hud.extras.hotbar_locked = true;
        hud.extras.selected_item_name = "Tool".into();
        assert!(!hud.click_hotbar_slot(2));
        assert_eq!(hud.extras.selected_item_name, "Tool");
        hud.cycle_slot(1);
        assert_eq!(hud.selected_slot, 1);
        assert!(hud.extras.selected_item_name.is_empty());
        hud.extras.hotbar_locked = false;
        assert!(hud.click_hotbar_slot(2));
        hud.set_slot(2, HotbarSlot::new(ItemId::MIN, 5));
        hud.extras.selected_item_name = "Stack".into();
        hud.set_slot(2, HotbarSlot::new(ItemId::MIN, 4));
        assert_eq!(hud.extras.selected_item_name, "Stack");
        hud.set_slot(2, HotbarSlot::default());
        assert!(hud.extras.selected_item_name.is_empty());
    }

    #[test]
    fn classic_red_hearts_and_golden_life_fruit_hearts() {
        let mut hud = HudModel::new();
        hud.set_life_and_max(30, 100);
        let hearts = hud.heart_display();
        assert_eq!(hearts.red_hearts, 5);
        assert_eq!(hearts.golden_hearts, 0);
        assert_eq!(hearts.full_hearts, 1);
        assert_close(hearts.partial_fill, 0.5);

        hud.set_life_and_max(400, 400);
        let hearts = hud.heart_display();
        assert_eq!(hearts.red_hearts, MAX_RED_HEARTS);
        assert_eq!(hearts.golden_hearts, 0);
        assert_eq!(hearts.full_hearts, 20);
        assert_close(hearts.partial_fill, 0.0);

        // Partial life-fruit progress adds a golden heart slot.
        hud.set_life_and_max(405, 405);
        let hearts = hud.heart_display();
        assert_eq!(hearts.red_hearts, 20);
        assert_eq!(hearts.golden_hearts, 1);
        assert_eq!(hearts.full_hearts, 20);
        assert_close(hearts.partial_fill, 0.25);

        hud.set_life_and_max(420, 420);
        let hearts = hud.heart_display();
        assert_eq!(hearts.red_hearts, 20);
        assert_eq!(hearts.golden_hearts, 1);
        assert_eq!(hearts.full_hearts, 21);
        assert_close(hearts.partial_fill, 0.0);

        hud.set_life_and_max(500, 500);
        let hearts = hud.heart_display();
        assert_eq!(hearts.red_hearts, 20);
        assert_eq!(hearts.golden_hearts, 5);
        assert_eq!(hearts.full_hearts, 25);
        assert_close(hearts.partial_fill, 0.0);
        assert_close(hud.life_fraction(), 1.0);
    }

    #[test]
    fn vitals_clamp_to_supported_caps() {
        let mut hud = HudModel::new();
        hud.set_life_and_max(9999, 9999);
        assert_eq!(hud.max_life, MAX_LIFE_CAP);
        assert_eq!(hud.life, MAX_LIFE_CAP);

        hud.set_max_life(60);
        assert_eq!(hud.max_life, 60);
        assert_eq!(hud.life, 60);

        hud.set_life(100);
        assert_eq!(hud.life, 60);
        hud.damage(100);
        assert_eq!(hud.life, 0);
        hud.heal(500);
        assert_eq!(hud.life, 60);

        hud.set_mana_and_max(999, 999);
        assert_eq!(hud.max_mana, MAX_MANA_CAP);
        assert_eq!(hud.mana, MAX_MANA_CAP);
        hud.spend_mana(15);
        assert_eq!(hud.mana, MAX_MANA_CAP - 15);
        hud.restore_mana(1000);
        assert_eq!(hud.mana, MAX_MANA_CAP);

        hud.set_max_breath(9999);
        assert_eq!(hud.max_breath, MAX_BREATH_CAP);
        hud.set_breath(10_000);
        assert_eq!(hud.breath, MAX_BREATH_CAP);
        hud.set_breath(45);
        assert_eq!(hud.filled_breath_bubbles(), 3);
        assert_close(hud.breath_fraction(), 45.0 / 400.0);
    }

    #[test]
    fn mana_stars_track_full_and_partial_stars() {
        let mut hud = HudModel::new();
        hud.set_mana_and_max(50, 200);
        let stars = hud.mana_display();
        assert_eq!(stars.stars, 10);
        assert_eq!(stars.full_stars, 2);
        assert_close(stars.partial_fill, 0.5);
        assert_close(hud.mana_fraction(), 0.25);

        hud.set_mana_and_max(400, 400);
        let stars = hud.mana_display();
        assert_eq!(stars.stars, MAX_MANA_STARS);
        assert_eq!(stars.full_stars, 20);
        assert_close(stars.partial_fill, 0.0);

        let mut empty = HudModel::new();
        empty.set_life_and_max(0, 0);
        empty.set_mana_and_max(0, 0);
        assert_eq!(empty.heart_display(), HeartDisplay::default());
        assert_eq!(empty.mana_display(), StarDisplay::default());
        assert_close(empty.life_fraction(), 0.0);
        assert_close(empty.mana_fraction(), 0.0);
    }

    #[test]
    fn buffs_refresh_tick_and_expire() {
        let buff_a = BuffId::new(1).unwrap();
        let buff_b = BuffId::new(2).unwrap();
        let mut hud = HudModel::new();

        hud.apply_buff(buff_a, 5);
        hud.apply_buff(buff_b, 10);
        assert!(hud.has_buff(buff_a));
        assert_eq!(hud.buff_remaining(buff_a), Some(5));

        // Reapplying with shorter duration does not shorten the buff.
        hud.apply_buff(buff_a, 2);
        assert_eq!(hud.buff_remaining(buff_a), Some(5));
        // Reapplying with longer duration refreshes it.
        hud.apply_buff(buff_a, 8);
        assert_eq!(hud.buff_remaining(buff_a), Some(8));

        hud.advance_buffs(5);
        assert_eq!(hud.buffs.len(), 2);
        assert_eq!(hud.buff_remaining(buff_a), Some(3));
        assert_eq!(hud.buff_remaining(buff_b), Some(5));

        hud.advance_buffs(3);
        assert!(!hud.has_buff(buff_a));
        assert_eq!(hud.buff_remaining(buff_b), Some(2));

        hud.advance_buffs(10);
        assert!(hud.buffs.is_empty());

        hud.apply_buff(buff_b, 0);
        assert!(!hud.has_buff(buff_b));
        hud.apply_buff(buff_b, 4);
        assert!(hud.remove_buff(buff_b));
        assert!(!hud.remove_buff(buff_b));
    }

    #[test]
    fn hotbar_selection_cycles_and_slots_update() {
        let item = ItemId::new(5).unwrap();
        let mut hud = HudModel::new();
        assert!(hud.select_slot(3));
        assert_eq!(hud.selected_slot, 3);
        assert!(!hud.select_slot(MAX_HOTBAR_SLOTS));
        assert_eq!(hud.selected_slot, 3);

        hud.cycle_slot(1);
        assert_eq!(hud.selected_slot, 4);
        hud.cycle_slot(-5);
        assert_eq!(hud.selected_slot, 9);
        hud.cycle_slot(1);
        assert_eq!(hud.selected_slot, 0);

        assert!(hud.set_slot(0, HotbarSlot::new(item, 42)));
        assert!(!hud.set_slot(MAX_HOTBAR_SLOTS, HotbarSlot::new(item, 1)));
        let slot = hud.selected_hotbar_slot().unwrap();
        assert_eq!(slot.item, Some(item));
        assert_eq!(slot.stack, 42);
        assert!(!slot.is_empty());
        assert!(HotbarSlot::default().is_empty());
        assert!(HotbarSlot::new(item, 0).is_empty());
    }

    #[test]
    fn boss_bar_status_and_debug_overlay() {
        let mut hud = HudModel::new();
        assert!(hud.boss_bar.is_none());
        hud.set_boss_bar("Eye of Cthulhu", 900, 1000);
        let bar = hud.boss_bar.as_ref().unwrap();
        assert_eq!(bar.health, 900);
        assert_close(bar.fraction(), 0.9);
        assert_eq!(BossBar::new("x", 50, 0).fraction(), 0.0);
        assert_eq!(BossBar::new("x", 500, 200).health, 200);
        hud.clear_boss_bar();
        assert!(hud.boss_bar.is_none());

        hud.set_status("You feel an evil presence watching you...");
        assert_eq!(
            hud.status_text.as_deref(),
            Some("You feel an evil presence watching you...")
        );
        hud.set_status("");
        assert!(hud.status_text.is_none());
        hud.set_status("Ready");
        hud.clear_status();
        assert!(hud.status_text.is_none());

        assert!(!hud.debug_overlay.visible);
        hud.toggle_debug_overlay();
        assert!(hud.debug_overlay.visible);
        hud.set_debug_overlay(DebugOverlay {
            visible: true,
            fps: 60,
            tick: 1234,
            position: IVec2::new(10, 20),
            detail: Some("net ok".to_string()),
        });
        assert_eq!(hud.debug_overlay.fps, 60);
        hud.set_debug_visible(false);
        assert!(!hud.debug_overlay.visible);
    }
}
