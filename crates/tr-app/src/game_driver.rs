//! Backend-agnostic 60 Hz playable runtime controller.
//!
//! [`GameDriver`] bridges raw desktop input or mobile dual-stick touch input
//! into a deterministic fixed-timestep [`GameSession`], mirrors authoritative
//! simulation state into [`tr_ui::UiState`], follows the player with a clamped
//! [`Camera2D`], feeds [`crate::audio::AudioMixer`], and builds overlay scenes
//! for the software renderer. It contains no platform or windowing calls so it
//! compiles for both desktop and Android targets.

use crate::audio::{AudioClip, AudioMixer, PlayParams, SoundClipId};
use crate::renderer::{RenderActor, RenderHud, RenderProjectile, SceneOverlay};
use tr_core::{Color, IVec2, ItemId, Rect, TileId, Vec2};
use tr_render::Camera2D;
use tr_sim::physics::MoveInput;
use tr_sim::session::{GameSession, SessionInput};
use tr_sim::tiles::TILE_SIZE_F32;
use tr_ui::hud::MAX_HOTBAR_SLOTS;
use tr_ui::{ButtonAction, ControlLayout, MapState, Touch, TouchState, UiState};

/// Fixed simulation timestep in seconds (60 Hz).
pub const FIXED_DT: f32 = 1.0 / 60.0;
/// Maximum frame delta accepted before clamping, guarding against spiral of death.
pub const MAX_FRAME_DT: f32 = 0.1;
/// Maximum number of fixed simulation ticks executed for a single frame.
pub const MAX_TICKS_PER_FRAME: u32 = 6;
/// Default viewport width in screen pixels.
pub const DEFAULT_VIEWPORT_WIDTH: u32 = 320;
/// Default viewport height in screen pixels.
pub const DEFAULT_VIEWPORT_HEIGHT: u32 = 240;
/// Minimum camera zoom multiplier.
pub const MIN_CAMERA_ZOOM: f32 = 0.25;
/// Maximum camera zoom multiplier.
pub const MAX_CAMERA_ZOOM: f32 = 4.0;

const CAMERA_FOLLOW_RATE: f32 = 12.0;
const AIM_REACH_PX: f32 = 192.0;
const ACCUMULATOR_EPSILON: f32 = 1e-5;
const HEALING_POTION_ITEM_ID: u16 = 28;
const HOTBAR_SLOT_LIMIT: usize = tr_sim::inventory::HOTBAR_SLOTS;

/// Raw keyboard and mouse input sampled for one desktop frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RawDesktopInput {
    /// Whether the move-left key is held.
    pub move_left: bool,
    /// Whether the move-right key is held.
    pub move_right: bool,
    /// Whether the move-up key is held (also holds jump).
    pub move_up: bool,
    /// Whether the move-down key is held (drops through platforms).
    pub move_down: bool,
    /// Whether the jump button is held.
    pub jump_held: bool,
    /// Whether the jump button was pressed this frame.
    pub jump_just_pressed: bool,
    /// Whether the primary mouse button is held.
    pub primary_held: bool,
    /// Whether the primary mouse button was pressed this frame.
    pub primary_just_pressed: bool,
    /// Whether the secondary mouse button was pressed this frame.
    pub secondary_just_pressed: bool,
    /// Cursor position in viewport screen pixels.
    pub cursor_screen: Vec2,
    /// Number-row hotbar key (`1..=9`, `0` or `10` for slot ten).
    pub hotbar_key: Option<u8>,
    /// Whether quick-heal was requested this frame.
    pub quick_heal: bool,
    /// Whether the inventory toggle was requested this frame.
    pub toggle_inventory: bool,
    /// Whether the map toggle was requested this frame.
    pub toggle_map: bool,
    /// Whether the pause toggle was requested this frame.
    pub toggle_pause: bool,
    /// Mouse wheel delta (positive scrolls toward later hotbar slots).
    pub scroll_delta: i32,
}

/// Input snapshot for one rendered frame from either backend.
#[derive(Clone, Debug, PartialEq)]
pub enum FrameControl {
    /// Desktop keyboard and mouse frame.
    Desktop(RawDesktopInput),
    /// Mobile touch contacts in viewport pixels plus the current viewport.
    Mobile {
        /// Active touch contacts for this frame.
        touches: Vec<Touch>,
        /// Current viewport rectangle in screen pixels.
        viewport: Rect,
    },
}

impl From<RawDesktopInput> for FrameControl {
    fn from(input: RawDesktopInput) -> Self {
        Self::Desktop(input)
    }
}

/// Summary of the simulation work performed for one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriverFrameResult {
    /// Number of fixed 60 Hz simulation ticks advanced this frame.
    pub ticks: u32,
    /// Alias of [`Self::ticks`] with an explicit name.
    pub ticks_stepped: u32,
    /// Whether the driver is paused after processing this frame.
    pub paused: bool,
    /// Cumulative simulation tick count after this frame.
    pub tick_count: u64,
    /// Tiles mined this frame.
    pub tiles_mined: u32,
    /// Tiles placed this frame.
    pub tiles_placed: u32,
    /// Active NPC count after this frame.
    pub active_npcs: usize,
    /// Active projectile count after this frame.
    pub active_projectiles: usize,
}

/// Sound effect slots triggered by [`GameDriver`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverSound {
    /// A tile was mined.
    TileMined,
    /// A tile was placed.
    TilePlaced,
    /// The local player took damage.
    PlayerHurt,
    /// The local player healed life.
    PlayerHeal,
}

#[derive(Clone, Copy, Debug, Default)]
struct DriverSounds {
    tile_mined: Option<SoundClipId>,
    tile_placed: Option<SoundClipId>,
    player_hurt: Option<SoundClipId>,
    player_heal: Option<SoundClipId>,
}

impl DriverSounds {
    fn clip(self, event: DriverSound) -> Option<SoundClipId> {
        match event {
            DriverSound::TileMined => self.tile_mined,
            DriverSound::TilePlaced => self.tile_placed,
            DriverSound::PlayerHurt => self.player_hurt,
            DriverSound::PlayerHeal => self.player_heal,
        }
    }

    fn set(&mut self, event: DriverSound, clip: Option<SoundClipId>) {
        match event {
            DriverSound::TileMined => self.tile_mined = clip,
            DriverSound::TilePlaced => self.tile_placed = clip,
            DriverSound::PlayerHurt => self.player_hurt = clip,
            DriverSound::PlayerHeal => self.player_heal = clip,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AimSource {
    Screen(Vec2),
    Direction { dir: Vec2, active: bool },
    Player,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TickPlan {
    move_x: f32,
    jump_held: bool,
    jump_pressed: bool,
    down: bool,
    primary_held: bool,
    primary_just_pressed: bool,
    secondary_just_pressed: bool,
    aim: AimSource,
    quick_heal: bool,
}

impl Default for TickPlan {
    fn default() -> Self {
        Self {
            move_x: 0.0,
            jump_held: false,
            jump_pressed: false,
            down: false,
            primary_held: false,
            primary_just_pressed: false,
            secondary_just_pressed: false,
            aim: AimSource::Player,
            quick_heal: false,
        }
    }
}

/// Unified 60 Hz runtime controller shared by desktop and mobile shells.
pub struct GameDriver {
    /// Authoritative deterministic simulation session.
    pub session: GameSession,
    /// Presentation state including HUD, inventory panel, map, and settings.
    pub ui: UiState,
    /// Authoritative touch tracking state for mobile controls.
    pub touch: TouchState,
    /// Active camera transform in world pixels.
    pub camera: Camera2D,
    /// Software stereo mixer for triggered sound effects.
    pub audio: AudioMixer,
    /// Fixed-timestep leftover accumulator in seconds.
    pub accumulator: f32,
    /// Whether simulation stepping is paused.
    pub paused: bool,
    /// Number of simulation ticks advanced by this driver.
    pub tick_count: u64,
    /// Viewport rectangle in screen pixels.
    pub viewport: Rect,
    facing_right: bool,
    prev_move_up: bool,
    sounds: DriverSounds,
    synced_layout: ControlLayout,
}

impl GameDriver {
    /// Create a driver with the default minimum desktop viewport.
    pub fn new(session: GameSession) -> Self {
        Self::with_viewport(
            session,
            Rect::new(0, 0, DEFAULT_VIEWPORT_WIDTH, DEFAULT_VIEWPORT_HEIGHT),
        )
    }

    /// Create a driver using an explicit screen-space viewport.
    pub fn with_viewport(session: GameSession, viewport: Rect) -> Self {
        let map = MapState::new(session.world.width() as u32, session.world.height() as u32);
        let mut ui = UiState::new();
        ui.map = map;
        let touch = TouchState::new();
        ui.touch = touch.clone();
        let synced_layout = touch.layout().clone();
        let tick_count = session.tick;
        let facing_right = session.player.body.velocity.x >= 0.0;
        let mut driver = Self {
            session,
            ui,
            touch,
            camera: Camera2D::new(Vec2::ZERO, 1.0, viewport),
            audio: AudioMixer::new(),
            accumulator: 0.0,
            paused: false,
            tick_count,
            viewport,
            facing_right,
            prev_move_up: false,
            sounds: DriverSounds::default(),
            synced_layout,
        };
        driver.camera.position = player_center(&driver.session);
        driver.clamp_camera_to_world();
        driver.sync_hud();
        driver.mark_explored();
        driver
    }

    /// Update the screen-space viewport and re-clamp the camera.
    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = viewport;
        self.camera.viewport = viewport;
        self.clamp_camera_to_world();
    }

    /// Set the camera zoom multiplier, clamped to the supported range.
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() && zoom > 0.0 {
            self.camera.zoom = zoom.clamp(MIN_CAMERA_ZOOM, MAX_CAMERA_ZOOM);
            self.clamp_camera_to_world();
        }
    }

    /// Toggle the paused flag and return the new paused state.
    pub fn toggle_pause(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    /// Register an audio clip for one driver sound slot.
    pub fn register_sound(&mut self, event: DriverSound, clip: AudioClip) -> SoundClipId {
        let id = self.audio.register_clip(clip);
        self.sounds.set(event, Some(id));
        id
    }

    /// Assign or clear the clip handle used for one driver sound slot.
    pub fn set_sound_clip(&mut self, event: DriverSound, clip: Option<SoundClipId>) {
        self.sounds.set(event, clip);
    }

    /// Advance one rendered frame using desktop or mobile input.
    pub fn step_frame(&mut self, dt_seconds: f32, input: FrameControl) -> DriverFrameResult {
        if self.camera.viewport != self.viewport {
            self.camera.viewport = self.viewport;
            self.clamp_camera_to_world();
        }

        let mut toggle_pause = false;
        let plan = match input {
            FrameControl::Desktop(raw) => {
                toggle_pause = raw.toggle_pause;
                if let Some(key) = raw.hotbar_key
                    && let Some(index) = hotbar_index_from_key(key)
                {
                    self.session.player.inventory.select_hotbar(index);
                }
                if raw.scroll_delta != 0 {
                    self.session.player.inventory.cycle_hotbar(raw.scroll_delta);
                }
                if raw.toggle_inventory {
                    self.ui.toggle_inventory();
                }
                if raw.toggle_map {
                    self.ui.map.cycle_mode();
                }
                let up_edge = raw.move_up && !self.prev_move_up;
                self.prev_move_up = raw.move_up;
                TickPlan {
                    move_x: axis(raw.move_right, raw.move_left),
                    jump_held: raw.jump_held || raw.move_up,
                    jump_pressed: raw.jump_just_pressed || up_edge,
                    down: raw.move_down,
                    primary_held: raw.primary_held,
                    primary_just_pressed: raw.primary_just_pressed,
                    secondary_just_pressed: raw.secondary_just_pressed,
                    aim: AimSource::Screen(raw.cursor_screen),
                    quick_heal: raw.quick_heal,
                }
            }
            FrameControl::Mobile { touches, viewport } => {
                self.set_viewport(viewport);
                self.sync_touch_layout();
                let frame = self.touch.update(&touches);
                self.ui.touch = self.touch.clone();
                self.synced_layout = self.touch.layout().clone();
                self.prev_move_up = false;

                if frame.pressed(ButtonAction::ZoomIn) {
                    self.set_zoom(self.camera.effective_zoom() * 1.1);
                }
                if frame.pressed(ButtonAction::ZoomOut) {
                    self.set_zoom(self.camera.effective_zoom() / 1.1);
                }
                if frame.pressed(ButtonAction::Inventory) {
                    self.ui.toggle_inventory();
                }
                if frame.pressed(ButtonAction::Map) {
                    self.ui.map.cycle_mode();
                }
                if frame.layout_editing {
                    TickPlan::default()
                } else {
                    let aim_active = frame.aim_active && frame.aim.length_squared() > 1e-6;
                    TickPlan {
                        move_x: frame.movement.x,
                        jump_held: frame.held(ButtonAction::Jump) || frame.swipe_up_jump,
                        jump_pressed: frame.pressed(ButtonAction::Jump) || frame.swipe_up_jump,
                        down: frame.drop_through || frame.movement.y > 0.7,
                        primary_held: frame.auto_fire || frame.held(ButtonAction::Interact),
                        primary_just_pressed: frame.auto_fire
                            || frame.pressed(ButtonAction::Interact),
                        secondary_just_pressed: frame.pressed(ButtonAction::SmartCursor),
                        aim: AimSource::Direction {
                            dir: frame.aim,
                            active: aim_active,
                        },
                        quick_heal: frame.pressed(ButtonAction::QuickHeal),
                    }
                }
            }
        };

        if toggle_pause {
            self.paused = !self.paused;
        }

        if plan.move_x > 0.05 {
            self.facing_right = true;
        } else if plan.move_x < -0.05 {
            self.facing_right = false;
        }

        let mut steps = 0u32;
        if !self.paused {
            if dt_seconds.is_finite() && dt_seconds > 0.0 {
                self.accumulator += dt_seconds.min(MAX_FRAME_DT);
            }
            if self.accumulator > 0.0 {
                let raw_steps = ((self.accumulator + ACCUMULATOR_EPSILON) / FIXED_DT).floor();
                steps = if raw_steps.is_finite() && raw_steps > 0.0 {
                    (raw_steps as u32).min(MAX_TICKS_PER_FRAME)
                } else {
                    0
                };
                if steps > 0 {
                    self.accumulator -= steps as f32 * FIXED_DT;
                    if self.accumulator < 0.0 {
                        self.accumulator = 0.0;
                    }
                }
            }
        }

        let mut result = DriverFrameResult {
            ticks: steps,
            ticks_stepped: steps,
            paused: self.paused,
            ..DriverFrameResult::default()
        };

        for tick_index in 0..steps {
            let first = tick_index == 0;
            let aim_world = self.resolve_aim_world(plan.aim);
            let before_life = self.session.player.vitals.life;
            if first && plan.quick_heal {
                let _ = self.perform_quick_heal(aim_world);
            }
            let (session_input, use_item) = self.build_session_input(&plan, first, aim_world);
            if use_item {
                let _ = self.session.use_selected_item(aim_world);
            }
            let summary = self.session.step(session_input);
            let after_life = self.session.player.vitals.life;

            self.tick_count = self.tick_count.wrapping_add(1);
            result.tiles_mined += summary.tiles_mined;
            result.tiles_placed += summary.tiles_placed;

            if summary.tiles_mined > 0 {
                self.play_sound(DriverSound::TileMined);
            }
            if summary.tiles_placed > 0 {
                self.play_sound(DriverSound::TilePlaced);
            }
            if after_life < before_life {
                self.play_sound(DriverSound::PlayerHurt);
            } else if after_life > before_life {
                self.play_sound(DriverSound::PlayerHeal);
            }

            self.follow_camera(FIXED_DT);
        }

        self.sync_hud();
        self.mark_explored();
        result.tick_count = self.tick_count;
        result.paused = self.paused;
        result.active_npcs = self.session.npcs.active_count();
        result.active_projectiles = self.session.projectiles.active_count();
        result
    }

    /// Build the current overlay snapshot for the software renderer.
    pub fn build_scene_overlay(&self) -> SceneOverlay {
        let player = &self.session.player;
        let body = &player.body;
        let player_hp = if player.vitals.max_life > 0 {
            (player.vitals.life.max(0) as f32 / player.vitals.max_life as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut actors = Vec::with_capacity(1 + self.session.npcs.active_count());
        actors.push(RenderActor {
            pos: body.position,
            size: Vec2::new(body.width, body.height),
            color: if player.alive {
                Color::rgb(86, 168, 240)
            } else {
                Color::rgba(86, 168, 240, 96)
            },
            hp_ratio: Some(player_hp),
            facing_right: self.effective_facing_right(),
            is_player: true,
        });

        for npc in self.session.npcs.slots.iter().filter(|npc| npc.active) {
            let hp_ratio = if npc.max_life > 0 {
                Some((npc.life.max(0) as f32 / npc.max_life as f32).clamp(0.0, 1.0))
            } else {
                Some(1.0)
            };
            let color = if npc.friendly {
                Color::rgb(96, 200, 128)
            } else if npc.boss {
                Color::rgb(224, 72, 72)
            } else {
                Color::rgb(216, 112, 64)
            };
            actors.push(RenderActor {
                pos: npc.position,
                size: Vec2::new(npc.width, npc.height),
                color,
                hp_ratio,
                facing_right: npc.direction >= 0,
                is_player: false,
            });
        }

        let projectiles = self
            .session
            .projectiles
            .slots
            .iter()
            .filter(|projectile| projectile.active)
            .map(|projectile| {
                let width = if projectile.width > 0.0 {
                    projectile.width
                } else {
                    8.0
                };
                let height = if projectile.height > 0.0 {
                    projectile.height
                } else {
                    8.0
                };
                let center = Vec2::new(
                    projectile.position.x + width * 0.5,
                    projectile.position.y + height * 0.5,
                );
                RenderProjectile {
                    pos: center,
                    radius: (width.max(height) * 0.5).max(2.0),
                    color: if projectile.friendly {
                        Color::rgb(96, 220, 240)
                    } else {
                        Color::rgb(248, 120, 64)
                    },
                }
            })
            .collect();

        let inventory = &self.session.player.inventory;
        let hud = Some(RenderHud {
            life: player.vitals.life.max(0),
            max_life: player.vitals.max_life.max(0),
            mana: player.vitals.mana.max(0),
            max_mana: player.vitals.max_mana.max(0),
            hotbar_selected: inventory.selected_hotbar.min(MAX_HOTBAR_SLOTS - 1),
            hotbar_slots: MAX_HOTBAR_SLOTS,
        });

        SceneOverlay {
            actors,
            projectiles,
            hud,
        }
    }

    /// Render interleaved stereo 16-bit PCM from the owned audio mixer.
    pub fn mix_audio(&mut self, out_i16_stereo: &mut [i16]) {
        self.audio.mix_frames(out_i16_stereo);
    }

    /// Sync HUD vitals, buffs, hotbar, boss bar, and debug tick from the session.
    pub fn sync_hud(&mut self) {
        let vitals = &self.session.player.vitals;
        self.ui
            .hud
            .set_life_and_max(vitals.life.max(0) as u32, vitals.max_life.max(0) as u32);
        self.ui
            .hud
            .set_mana_and_max(vitals.mana.max(0) as u32, vitals.max_mana.max(0) as u32);
        self.ui.hud.buffs = self
            .session
            .player
            .buffs
            .iter()
            .map(|buff| tr_ui::ActiveBuff {
                buff: buff.id,
                remaining_ticks: buff.remaining_ticks,
            })
            .collect();

        let inventory = &self.session.player.inventory;
        for (index, slot) in self.ui.hud.hotbar.iter_mut().enumerate() {
            *slot = match inventory.slots.get(index).and_then(|stack| stack.as_ref()) {
                Some(stack) => tr_ui::HotbarSlot {
                    item: Some(stack.item_id),
                    stack: u32::from(stack.stack),
                    favorite: stack.favorited,
                },
                None => tr_ui::HotbarSlot::default(),
            };
        }
        self.ui.hud.selected_slot = inventory.selected_hotbar.min(MAX_HOTBAR_SLOTS - 1);
        self.sync_boss_bar();
        self.ui.hud.debug_overlay.tick = self.tick_count;
        self.ui.hud.debug_overlay.position = world_to_tile(player_center(&self.session));
    }

    fn sync_boss_bar(&mut self) {
        let bar = self.session.active_boss.as_ref().and_then(|encounter| {
            if !encounter.phase.is_alive() {
                return None;
            }
            let mut health = 0i64;
            let mut max_health = 0i64;
            for part in &encounter.parts {
                if part.active && part.max_life > 0 {
                    health += i64::from(part.life.max(0));
                    max_health += i64::from(part.max_life);
                }
            }
            if max_health <= 0 {
                return None;
            }
            Some((
                encounter.kind.name().to_string(),
                health as u32,
                max_health as u32,
            ))
        });
        match bar {
            Some((name, health, max_health)) => {
                self.ui.hud.set_boss_bar(name, health, max_health);
            }
            None => self.ui.hud.clear_boss_bar(),
        }
    }

    fn sync_touch_layout(&mut self) {
        if self.ui.touch.layout() != self.touch.layout() {
            if self.ui.touch.layout() != &self.synced_layout {
                let layout = self.ui.touch.layout().clone();
                self.touch.set_layout(layout);
            } else {
                let layout = self.touch.layout().clone();
                self.ui.touch.set_layout(layout);
            }
        }
    }

    pub(crate) fn effective_facing_right(&self) -> bool {
        let vx = self.session.player.body.velocity.x;
        if vx > 0.05 {
            true
        } else if vx < -0.05 {
            false
        } else {
            self.facing_right
        }
    }

    fn resolve_aim_world(&self, aim: AimSource) -> Vec2 {
        let center = player_center(&self.session);
        match aim {
            AimSource::Screen(screen) => self.camera.screen_to_world(screen),
            AimSource::Direction { dir, active } => {
                if active {
                    let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
                    if len.is_finite() && len > 1e-4 {
                        return Vec2::new(
                            center.x + dir.x / len * AIM_REACH_PX,
                            center.y + dir.y / len * AIM_REACH_PX,
                        );
                    }
                }
                center
            }
            AimSource::Player => center,
        }
    }

    fn build_session_input(
        &self,
        plan: &TickPlan,
        first_tick: bool,
        aim_world: Vec2,
    ) -> (SessionInput, bool) {
        let move_x = if plan.move_x.is_finite() {
            plan.move_x.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let mut input = SessionInput {
            move_input: MoveInput {
                move_x,
                jump: plan.jump_held,
                jump_pressed: first_tick && plan.jump_pressed,
                down: plan.down,
            },
            ..SessionInput::default()
        };
        let mut use_item = false;
        let primary = plan.primary_held || (first_tick && plan.primary_just_pressed);
        if primary {
            let target = world_to_tile(aim_world);
            let active = self
                .session
                .world
                .get(target)
                .is_some_and(|cell| cell.active.is_some());
            if active {
                input.mine_tile = Some(target);
            } else if let Some(tile) = self.selected_place_tile() {
                input.place_tile = Some((target, tile));
            } else {
                use_item = true;
            }
        }
        if first_tick && plan.secondary_just_pressed {
            use_item = true;
        }
        (input, use_item)
    }

    fn selected_place_tile(&self) -> Option<TileId> {
        let stack = self.session.player.inventory.selected_item()?;
        if let Some(catalog) = self.session.catalog() {
            if let Some(def) = catalog.item(stack.item_id) {
                return def.create_tile;
            }
        }
        match stack.item_id.get() {
            2 => TileId::new(0).ok(),
            3 => TileId::new(1).ok(),
            8 => TileId::new(4).ok(),
            36 => TileId::new(18).ok(),
            _ => None,
        }
    }

    fn perform_quick_heal(&mut self, aim: Vec2) -> bool {
        if !self.session.player.alive
            || self.session.player.vitals.life >= self.session.player.vitals.max_life
        {
            return false;
        }
        let Some(item_id) = self.find_healing_item() else {
            return false;
        };
        self.session.use_item(item_id, aim)
    }

    fn find_healing_item(&self) -> Option<ItemId> {
        let inventory = &self.session.player.inventory;
        if let Some(catalog) = self.session.catalog() {
            for stack in inventory.slots.iter().flatten() {
                if catalog
                    .item(stack.item_id)
                    .is_some_and(|def| def.heal_life > 0)
                {
                    return Some(stack.item_id);
                }
            }
        }
        inventory.slots.iter().flatten().find_map(|stack| {
            (stack.item_id.get() == HEALING_POTION_ITEM_ID).then_some(stack.item_id)
        })
    }

    fn follow_camera(&mut self, dt_seconds: f32) {
        let target = player_center(&self.session);
        let alpha = if dt_seconds.is_finite() && dt_seconds > 0.0 {
            1.0 - (-CAMERA_FOLLOW_RATE * dt_seconds).exp()
        } else {
            1.0
        };
        self.camera.position = Vec2::new(
            self.camera.position.x + (target.x - self.camera.position.x) * alpha,
            self.camera.position.y + (target.y - self.camera.position.y) * alpha,
        );
        self.clamp_camera_to_world();
    }

    fn clamp_camera_to_world(&mut self) {
        let zoom = self.camera.effective_zoom();
        let world_w = self.session.world.width() as f32 * TILE_SIZE_F32;
        let world_h = self.session.world.height() as f32 * TILE_SIZE_F32;
        let half_w = (self.camera.viewport.width as f32 * 0.5) / zoom;
        let half_h = (self.camera.viewport.height as f32 * 0.5) / zoom;
        self.camera.position = Vec2::new(
            clamp_camera_axis(self.camera.position.x, world_w, half_w),
            clamp_camera_axis(self.camera.position.y, world_h, half_h),
        );
    }

    fn mark_explored(&mut self) {
        let tile = world_to_tile(player_center(&self.session));
        self.ui.map.mark_explored_radius(tile, 2);
    }

    fn play_sound(&mut self, event: DriverSound) {
        let Some(clip) = self.sounds.clip(event) else {
            return;
        };
        let _ = self.audio.play_sfx(clip, PlayParams::new());
    }
}

/// World-space center of the local player's physics body.
pub fn player_center(session: &GameSession) -> Vec2 {
    let body = &session.player.body;
    Vec2::new(
        body.position.x + body.width * 0.5,
        body.position.y + body.height * 0.5,
    )
}

/// Convert a world-space pixel position to the tile containing it.
pub fn world_to_tile(position: Vec2) -> IVec2 {
    IVec2::new(
        floor_to_i32(position.x / TILE_SIZE_F32),
        floor_to_i32(position.y / TILE_SIZE_F32),
    )
}

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn axis(positive: bool, negative: bool) -> f32 {
    match (positive, negative) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    }
}

fn hotbar_index_from_key(key: u8) -> Option<usize> {
    match key {
        0 | 10 => Some(HOTBAR_SLOT_LIMIT - 1),
        1..=9 => Some(usize::from(key - 1)),
        _ => None,
    }
}

fn clamp_camera_axis(value: f32, world_extent: f32, half_view: f32) -> f32 {
    let value = if value.is_finite() {
        value
    } else {
        world_extent * 0.5
    };
    if world_extent <= half_view * 2.0 || world_extent <= 0.0 {
        world_extent * 0.5
    } else {
        value.clamp(half_view, world_extent - half_view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{ItemId, NpcId, ProjId};
    use tr_sim::inventory::ItemStack;
    use tr_sim::npc::{Npc, vanilla_template};
    use tr_sim::projectile::{ProjAiStyle, Projectile};
    use tr_sim::tiles::WorldTiles;
    use tr_ui::MapMode;

    fn tile(id: u16) -> TileId {
        TileId::new(id).expect("valid tile ID")
    }

    fn item(id: u16) -> ItemId {
        ItemId::new(id).expect("valid item ID")
    }

    fn test_session() -> GameSession {
        let mut world = WorldTiles::new(80, 40);
        let floor = tile(0);
        for x in 0..80 {
            world.set_tile(IVec2::new(x, 30), floor);
        }
        GameSession::from_tiles(world, IVec2::new(20, 29), 10, 20, 35)
    }

    fn idle_frame() -> FrameControl {
        FrameControl::Desktop(RawDesktopInput::default())
    }

    #[test]
    fn accumulator_steps_exact_ticks_and_clamps_large_dt() {
        let mut driver = GameDriver::with_viewport(test_session(), Rect::new(0, 0, 320, 240));

        let first = driver.step_frame(FIXED_DT, idle_frame());
        assert_eq!(first.ticks, 1);
        assert_eq!(first.ticks_stepped, 1);
        assert_eq!(driver.tick_count, 1);
        assert_eq!(driver.session.tick, 1);

        let second = driver.step_frame(3.0 * FIXED_DT, idle_frame());
        assert_eq!(second.ticks, 3);
        assert_eq!(driver.tick_count, 4);
        assert_eq!(driver.session.tick, 4);

        let clamped = driver.step_frame(5.0, idle_frame());
        assert_eq!(clamped.ticks, MAX_TICKS_PER_FRAME);
        assert_eq!(clamped.ticks, 6);
        assert_eq!(driver.tick_count, 10);
        assert_eq!(driver.session.tick, 10);
        assert!(driver.accumulator >= 0.0);
        assert!(driver.accumulator < FIXED_DT);
    }

    #[test]
    fn desktop_movement_jump_and_camera_follow_within_bounds() {
        let mut driver = GameDriver::with_viewport(test_session(), Rect::new(0, 0, 320, 240));
        let start_x = driver.session.player.body.position.x;
        let start_cam = driver.camera.position;
        let world_w = 80.0 * TILE_SIZE_F32;
        let world_h = 40.0 * TILE_SIZE_F32;

        let move_right = RawDesktopInput {
            move_right: true,
            ..RawDesktopInput::default()
        };
        for _ in 0..40 {
            let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(move_right));
            assert_eq!(result.ticks, 1);
            assert!(driver.camera.position.x >= 160.0 - 1e-3);
            assert!(driver.camera.position.x <= world_w - 160.0 + 1e-3);
            assert!(driver.camera.position.y >= 120.0 - 1e-3);
            assert!(driver.camera.position.y <= world_h - 120.0 + 1e-3);
        }
        assert!(driver.session.player.body.position.x > start_x + 8.0);
        assert!(driver.camera.position.x > start_cam.x);
        assert!((driver.camera.position.x - player_center(&driver.session).x).abs() < 200.0);

        let pre_jump_y = driver.session.player.body.position.y;
        for tick in 0..6 {
            let jump = RawDesktopInput {
                jump_held: true,
                jump_just_pressed: tick == 0,
                ..RawDesktopInput::default()
            };
            driver.step_frame(FIXED_DT, FrameControl::Desktop(jump));
        }
        assert!(driver.session.player.body.position.y < pre_jump_y);
        assert!(!driver.session.player.body.on_ground);

        // Pushing far right keeps the camera clamped inside the world.
        let far_right = RawDesktopInput {
            move_right: true,
            ..RawDesktopInput::default()
        };
        for _ in 0..200 {
            driver.step_frame(FIXED_DT, FrameControl::Desktop(far_right));
        }
        assert!(driver.camera.position.x <= world_w - 160.0 + 1e-3);
        assert!(driver.camera.position.x >= 160.0 - 1e-3);
    }

    #[test]
    fn pause_halts_simulation_but_ui_stays_responsive() {
        let mut driver = GameDriver::with_viewport(test_session(), Rect::new(0, 0, 320, 240));
        let start_pos = driver.session.player.body.position;

        let paused_frame = RawDesktopInput {
            toggle_pause: true,
            ..RawDesktopInput::default()
        };
        let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(paused_frame));
        assert!(driver.paused);
        assert!(result.paused);
        assert_eq!(result.ticks, 0);
        assert_eq!(driver.tick_count, 0);
        assert_eq!(driver.session.tick, 0);

        let paused_input = RawDesktopInput {
            move_right: true,
            jump_held: true,
            jump_just_pressed: true,
            toggle_inventory: true,
            toggle_map: true,
            hotbar_key: Some(2),
            ..RawDesktopInput::default()
        };
        let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(paused_input));
        assert_eq!(result.ticks, 0);
        assert_eq!(driver.tick_count, 0);
        assert_eq!(driver.session.tick, 0);
        assert_eq!(driver.session.player.body.position, start_pos);
        assert!(driver.ui.inventory.open);
        assert_eq!(driver.ui.map.mode, MapMode::Minimap);
        assert_eq!(driver.session.player.inventory.selected_hotbar, 1);
        assert_eq!(driver.ui.hud.selected_slot, 1);

        let unpause = RawDesktopInput {
            toggle_pause: true,
            ..RawDesktopInput::default()
        };
        let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(unpause));
        assert!(!driver.paused);
        assert!(!result.paused);
        assert_eq!(result.ticks, 1);
        assert_eq!(driver.tick_count, 1);
        assert_eq!(driver.session.tick, 1);
    }

    #[test]
    fn mobile_touch_controls_drive_player_movement() {
        let mut driver = GameDriver::with_viewport(test_session(), Rect::new(0, 0, 960, 540));
        let start_x = driver.session.player.body.position.x;
        let touch = Touch {
            id: 1,
            position: Vec2::new(200.0, 330.0),
        };
        for _ in 0..30 {
            let result = driver.step_frame(
                FIXED_DT,
                FrameControl::Mobile {
                    touches: vec![touch],
                    viewport: Rect::new(0, 0, 960, 540),
                },
            );
            assert_eq!(result.ticks, 1);
        }
        assert!(driver.session.player.body.position.x > start_x + 8.0);
        assert!(driver.touch.active_pointer_ids().contains(&1));
        assert!(driver.ui.touch.active_pointer_ids().contains(&1));

        // Pressing the inventory touch button toggles UI state without ticking
        // when paused.
        driver.paused = true;
        let inventory_touch = Touch {
            id: 2,
            position: Vec2::new(100.0, 60.0),
        };
        let result = driver.step_frame(
            FIXED_DT,
            FrameControl::Mobile {
                touches: vec![inventory_touch],
                viewport: Rect::new(0, 0, 960, 540),
            },
        );
        assert_eq!(result.ticks, 0);
        assert!(driver.ui.inventory.open);
    }

    #[test]
    fn build_scene_overlay_populates_player_npcs_projectiles_and_hud() {
        let mut session = test_session();
        session.player.vitals.life = 150;
        session.player.vitals.max_life = 200;
        session.player.vitals.mana = 40;
        session.player.vitals.max_mana = 60;
        session.player.inventory.select_hotbar(3);

        let npc_id = NpcId::new(1).expect("valid NPC ID");
        let npc_pos = Vec2::new(400.0, 420.0);
        session
            .npcs
            .spawn(Npc::new(vanilla_template(npc_id), npc_pos))
            .expect("npc slot");
        let proj_id = ProjId::new(1).expect("valid projectile ID");
        session
            .projectiles
            .spawn(Projectile::new(
                proj_id,
                ProjAiStyle::Bullet,
                0,
                Vec2::new(100.0, 120.0),
                Vec2::ZERO,
                8,
            ))
            .expect("projectile slot");

        let driver = GameDriver::with_viewport(session, Rect::new(0, 0, 320, 240));
        let overlay = driver.build_scene_overlay();

        assert_eq!(overlay.actors.len(), 2);
        let player_actor = overlay.actors[0];
        assert!(player_actor.is_player);
        assert_eq!(player_actor.pos, driver.session.player.body.position);
        assert_eq!(
            player_actor.size,
            Vec2::new(
                driver.session.player.body.width,
                driver.session.player.body.height
            )
        );
        assert_eq!(player_actor.hp_ratio, Some(150.0 / 200.0));
        let npc_actor = overlay.actors[1];
        assert!(!npc_actor.is_player);
        assert_eq!(npc_actor.pos, npc_pos);

        assert_eq!(overlay.projectiles.len(), 1);
        let projectile = overlay.projectiles[0];
        assert_eq!(projectile.pos, Vec2::new(104.0, 124.0));
        assert!(projectile.radius >= 2.0);

        let hud = overlay.hud.expect("overlay HUD");
        assert_eq!(hud.life, 150);
        assert_eq!(hud.max_life, 200);
        assert_eq!(hud.mana, 40);
        assert_eq!(hud.max_mana, 60);
        assert_eq!(hud.hotbar_selected, 3);
        assert_eq!(hud.hotbar_slots, MAX_HOTBAR_SLOTS);

        assert_eq!(driver.ui.hud.life, 150);
        assert_eq!(driver.ui.hud.max_life, 200);
        assert_eq!(driver.ui.hud.mana, 40);
        assert_eq!(driver.ui.hud.max_mana, 60);
        assert_eq!(driver.ui.hud.selected_slot, 3);
        assert_eq!(driver.ui.hud.hotbar[0].item, Some(item(3509)));
        assert_eq!(driver.ui.hud.hotbar[3].item, Some(item(8)));
        assert_eq!(driver.ui.hud.hotbar[3].stack, 20);
    }

    #[test]
    fn mining_placing_healing_trigger_audio_and_sync_boss_bar() {
        let mut driver = GameDriver::with_viewport(test_session(), Rect::new(0, 0, 320, 240));
        let clip = AudioClip {
            sample_rate: 44_100,
            channels: 1,
            samples: vec![8_000; 128],
        };
        driver.register_sound(DriverSound::TileMined, clip.clone());
        driver.register_sound(DriverSound::TilePlaced, clip.clone());
        driver.register_sound(DriverSound::PlayerHurt, clip.clone());
        driver.register_sound(DriverSound::PlayerHeal, clip);

        let target = IVec2::new(22, 30);
        assert!(
            driver
                .session
                .world
                .get(target)
                .is_some_and(|cell| cell.active.is_some())
        );
        let target_world = Vec2::new(
            target.x as f32 * TILE_SIZE_F32 + TILE_SIZE_F32 * 0.5,
            target.y as f32 * TILE_SIZE_F32 + TILE_SIZE_F32 * 0.5,
        );
        let screen = driver.camera.world_to_screen(target_world);
        let mine = RawDesktopInput {
            primary_held: true,
            primary_just_pressed: true,
            cursor_screen: screen,
            ..RawDesktopInput::default()
        };
        let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(mine));
        assert_eq!(result.tiles_mined, 1);
        assert!(
            driver
                .session
                .world
                .get(target)
                .is_some_and(|cell| cell.active.is_none())
        );
        assert_eq!(driver.audio.active_voice_count(), 1);

        // Select torches and place one back into the empty tile.
        driver.session.player.inventory.select_hotbar(3);
        let place = RawDesktopInput {
            primary_held: true,
            primary_just_pressed: true,
            cursor_screen: screen,
            ..RawDesktopInput::default()
        };
        let result = driver.step_frame(FIXED_DT, FrameControl::Desktop(place));
        assert_eq!(result.tiles_placed, 1);
        assert!(
            driver
                .session
                .world
                .get(target)
                .is_some_and(|cell| cell.active.is_some())
        );
        assert_eq!(driver.audio.active_voice_count(), 2);

        // Quick-heal uses a healing potion and triggers the heal sound.
        driver.session.player.vitals.life = 40;
        driver.session.player.vitals.max_life = 100;
        driver.session.player.inventory.slots[4] = Some(ItemStack::new(item(28), 1, 30));
        let result = driver.step_frame(
            FIXED_DT,
            FrameControl::Desktop(RawDesktopInput {
                quick_heal: true,
                ..RawDesktopInput::default()
            }),
        );
        assert_eq!(result.ticks, 1);
        assert_eq!(driver.session.player.vitals.life, 90);
        assert_eq!(driver.audio.active_voice_count(), 3);

        let mut mixed = [0i16; 64];
        driver.mix_audio(&mut mixed);
        assert!(mixed.iter().any(|&sample| sample != 0));

        // Boss bar tracks living boss parts.
        assert!(
            driver
                .session
                .spawn_boss(tr_sim::bosses::BossKind::KingSlime)
        );
        driver.step_frame(0.0, idle_frame());
        let bar = driver.ui.hud.boss_bar.as_ref().expect("boss bar");
        assert!(!bar.name.is_empty());
        assert!(bar.max_health > 0);
        assert!(bar.health > 0);
        assert_eq!(bar.health, bar.max_health);
    }
}
