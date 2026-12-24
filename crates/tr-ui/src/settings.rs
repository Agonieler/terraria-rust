//! Settings views and changes for the application shell.
//!
//! Fields are public so the settings screen can bind directly to them.
//! Call [`Settings::validate`] (or [`Settings::sanitized`] for a corrected copy)
//! before applying values to the shell or touch layout.

use tr_core::Color;

pub const MIN_UI_SCALE: f32 = 0.75;
pub const MAX_UI_SCALE: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    #[default]
    General,
    Interface,
    Video,
    Volume,
    Cursor,
    Controls,
}

impl SettingsTab {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Interface,
        Self::Video,
        Self::Volume,
        Self::Cursor,
        Self::Controls,
    ];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn previous(self) -> Self {
        Self::ALL[(self as usize + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResourceBarStyle {
    #[default]
    Classic,
    Fancy,
    Bars,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LightingMode {
    #[default]
    Color,
    White,
    Retro,
    Trippy,
}

/// Smallest accepted logical resolution width.
pub const MIN_RESOLUTION_WIDTH: u32 = 320;
/// Smallest accepted logical resolution height.
pub const MIN_RESOLUTION_HEIGHT: u32 = 240;
/// Largest accepted logical resolution width.
pub const MAX_RESOLUTION_WIDTH: u32 = 7680;
/// Largest accepted logical resolution height.
pub const MAX_RESOLUTION_HEIGHT: u32 = 4320;
/// Smallest accepted frame rate cap.
pub const MIN_FRAME_RATE_LIMIT: u32 = 30;
/// Largest accepted frame rate cap.
pub const MAX_FRAME_RATE_LIMIT: u32 = 240;
/// Smallest accepted render scale multiplier.
pub const MIN_RENDER_SCALE: f32 = 0.25;
/// Largest accepted render scale multiplier.
pub const MAX_RENDER_SCALE: f32 = 2.0;
/// Smallest accepted mouse sensitivity.
pub const MIN_MOUSE_SENSITIVITY: f32 = 0.1;
/// Largest accepted mouse sensitivity.
pub const MAX_MOUSE_SENSITIVITY: f32 = 4.0;
/// Largest accepted normalized stick deadzone.
pub const MAX_CONTROL_DEADZONE: f32 = 0.5;
/// Default touch control overlay opacity.
pub const DEFAULT_TOUCH_OPACITY: f32 = 0.7;
/// Fallback language tag.
pub const DEFAULT_LANGUAGE: &str = "en-US";
/// Maximum language tag length in characters.
pub const MAX_LANGUAGE_CHARS: usize = 32;

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn clamp_unit(value: f32, fallback: f32) -> f32 {
    clamp_finite(value, 0.0, 1.0, fallback)
}

fn normalize_language(language: &str) -> String {
    let cleaned: String = language
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_LANGUAGE_CHARS)
        .collect();
    if cleaned.is_empty() {
        DEFAULT_LANGUAGE.to_string()
    } else {
        cleaned
    }
}

/// Preferred input device or automatic selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputMode {
    /// Switch between desktop and touch controls based on available input.
    #[default]
    Auto,
    /// Desktop keyboard and mouse.
    KeyboardMouse,
    /// Touch screen with the virtual control layout.
    Touch,
}

/// Rendering and window settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsSettings {
    /// Whether the window is fullscreen.
    pub fullscreen: bool,
    /// Whether vertical sync is requested.
    pub vsync: bool,
    /// Logical resolution width.
    pub width: u32,
    /// Logical resolution height.
    pub height: u32,
    /// Frame rate cap in frames per second.
    pub frame_rate_limit: u32,
    /// Render resolution scale multiplier.
    pub render_scale: f32,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: true,
            width: 1280,
            height: 720,
            frame_rate_limit: 60,
            render_scale: 1.0,
        }
    }
}

impl GraphicsSettings {
    /// Clamp resolution, frame rate cap, and render scale into supported ranges.
    pub fn sanitize(&mut self) {
        self.width = self.width.clamp(MIN_RESOLUTION_WIDTH, MAX_RESOLUTION_WIDTH);
        self.height = self
            .height
            .clamp(MIN_RESOLUTION_HEIGHT, MAX_RESOLUTION_HEIGHT);
        self.frame_rate_limit = self
            .frame_rate_limit
            .clamp(MIN_FRAME_RATE_LIMIT, MAX_FRAME_RATE_LIMIT);
        self.render_scale =
            clamp_finite(self.render_scale, MIN_RENDER_SCALE, MAX_RENDER_SCALE, 1.0);
    }
}

/// Volume and mute settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioSettings {
    /// Master output volume in `0..=1`.
    pub master_volume: f32,
    /// Music volume in `0..=1`.
    pub music_volume: f32,
    /// Sound effect volume in `0..=1`.
    pub sound_volume: f32,
    /// Ambient volume in `0..=1`.
    pub ambient_volume: f32,
    /// Whether all audio is muted.
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master_volume: 1.0,
            music_volume: 0.8,
            sound_volume: 0.8,
            ambient_volume: 0.7,
            muted: false,
        }
    }
}

impl AudioSettings {
    pub fn set_master_volume(&mut self, value: f32) {
        self.master_volume = clamp_unit(value, 1.0);
    }

    pub fn set_music_volume(&mut self, value: f32) {
        self.music_volume = clamp_unit(value, 0.8);
    }

    pub fn set_sound_volume(&mut self, value: f32) {
        self.sound_volume = clamp_unit(value, 0.8);
    }

    pub fn set_ambient_volume(&mut self, value: f32) {
        self.ambient_volume = clamp_unit(value, 0.7);
    }

    /// Clamp all volumes into `0..=1`.
    pub fn sanitize(&mut self) {
        self.set_master_volume(self.master_volume);
        self.set_music_volume(self.music_volume);
        self.set_sound_volume(self.sound_volume);
        self.set_ambient_volume(self.ambient_volume);
    }
}

/// Desktop and mobile control preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlsSettings {
    /// Mouse look sensitivity in `MIN_MOUSE_SENSITIVITY..=MAX_MOUSE_SENSITIVITY`.
    pub mouse_sensitivity: f32,
    /// Normalized virtual stick deadzone in `0..=MAX_CONTROL_DEADZONE`.
    pub deadzone: f32,
    /// Whether the aim stick auto-fires past its threshold.
    pub auto_fire: bool,
    /// Whether light aim assistance is enabled.
    pub aim_assist: bool,
    /// Whether touch interactions may produce haptic feedback.
    pub haptic_feedback: bool,
}

impl Default for ControlsSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 1.0,
            deadzone: 0.15,
            auto_fire: true,
            aim_assist: true,
            haptic_feedback: true,
        }
    }
}

impl ControlsSettings {
    /// Clamp sensitivity and deadzone into supported ranges.
    pub fn sanitize(&mut self) {
        self.mouse_sensitivity = clamp_finite(
            self.mouse_sensitivity,
            MIN_MOUSE_SENSITIVITY,
            MAX_MOUSE_SENSITIVITY,
            1.0,
        );
        self.deadzone = clamp_finite(self.deadzone, 0.0, MAX_CONTROL_DEADZONE, 0.15);
    }
}

/// Complete application settings snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub autosave: bool,
    pub autopause: bool,
    pub map_enabled: bool,
    pub placement_preview: bool,
    pub smart_cursor_toggle: bool,
    pub resource_bar_style: ResourceBarStyle,
    pub ui_scale: f32,
    pub parallax_percent: u8,
    pub lighting_mode: LightingMode,
    pub backgrounds_enabled: bool,
    pub frame_skip: bool,
    pub cursor_color: Color,
    pub cursor_border_color: Color,
    /// Graphics and window options.
    pub graphics: GraphicsSettings,
    /// Audio volume options.
    pub audio: AudioSettings,
    /// Input sensitivity and assist options.
    pub controls: ControlsSettings,
    /// Preferred input mode.
    pub input_mode: InputMode,
    /// Touch control overlay opacity in `0..=1`.
    pub touch_opacity: f32,
    /// Language tag, such as `en-US`.
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autosave: true,
            autopause: false,
            map_enabled: true,
            placement_preview: true,
            smart_cursor_toggle: true,
            resource_bar_style: ResourceBarStyle::default(),
            ui_scale: 1.0,
            parallax_percent: 60,
            lighting_mode: LightingMode::default(),
            backgrounds_enabled: true,
            frame_skip: true,
            cursor_color: Color::WHITE,
            cursor_border_color: Color::BLACK,
            graphics: GraphicsSettings::default(),
            audio: AudioSettings::default(),
            controls: ControlsSettings::default(),
            input_mode: InputMode::default(),
            touch_opacity: DEFAULT_TOUCH_OPACITY,
            language: DEFAULT_LANGUAGE.to_string(),
        }
    }
}

impl Settings {
    /// Construct validated default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Clamp and normalize every setting in place.
    pub fn validate(&mut self) {
        self.set_ui_scale(self.ui_scale);
        self.set_parallax_percent(self.parallax_percent);
        self.graphics.sanitize();
        self.audio.sanitize();
        self.controls.sanitize();
        self.touch_opacity = clamp_unit(self.touch_opacity, DEFAULT_TOUCH_OPACITY);
        self.language = normalize_language(&self.language);
    }

    /// Return a validated copy, leaving `self` unchanged.
    pub fn sanitized(&self) -> Self {
        let mut copy = self.clone();
        copy.validate();
        copy
    }

    pub fn set_ui_scale(&mut self, scale: f32) {
        self.ui_scale = clamp_finite(scale, MIN_UI_SCALE, MAX_UI_SCALE, 1.0);
    }

    pub fn set_parallax_percent(&mut self, percent: u8) {
        self.parallax_percent = percent.min(100);
    }

    pub fn cycle_resource_bar_style(&mut self) -> ResourceBarStyle {
        use ResourceBarStyle::*;
        self.resource_bar_style = match self.resource_bar_style {
            Classic => Fancy,
            Fancy => Bars,
            Bars => Classic,
        };
        self.resource_bar_style
    }

    pub fn cycle_lighting_mode(&mut self) -> LightingMode {
        use LightingMode::*;
        self.lighting_mode = match self.lighting_mode {
            Color => White,
            White => Retro,
            Retro => Trippy,
            Trippy => Color,
        };
        self.lighting_mode
    }

    pub fn set_cursor_colors(&mut self, fill: Color, border: Color) {
        self.cursor_color = fill;
        self.cursor_border_color = border;
    }

    /// Set touch overlay opacity, clamping to `0..=1`.
    pub fn set_touch_opacity(&mut self, opacity: f32) {
        self.touch_opacity = clamp_unit(opacity, DEFAULT_TOUCH_OPACITY);
    }

    /// Set and normalize the language tag.
    pub fn set_language(&mut self, language: &str) {
        self.language = normalize_language(language);
    }

    /// Select the preferred input mode.
    pub fn set_input_mode(&mut self, mode: InputMode) {
        self.input_mode = mode;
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
    fn tabs_and_display_options_cycle_in_order() {
        use SettingsTab::*;
        let mut tab = SettingsTab::default();
        for expected in [General, Interface, Video, Volume, Cursor, Controls] {
            assert_eq!(tab, expected);
            assert_eq!(tab.next().previous(), tab);
            tab = tab.next();
        }
        assert_eq!(tab, General);
        let mut settings = Settings::default();
        for style in [
            ResourceBarStyle::Fancy,
            ResourceBarStyle::Bars,
            ResourceBarStyle::Classic,
        ] {
            assert_eq!(settings.cycle_resource_bar_style(), style);
        }
        for mode in [
            LightingMode::White,
            LightingMode::Retro,
            LightingMode::Trippy,
            LightingMode::Color,
        ] {
            assert_eq!(settings.cycle_lighting_mode(), mode);
        }
    }

    #[test]
    fn sliders_clamp_on_edit_and_when_loading_a_snapshot() {
        let mut settings = Settings::default();
        settings.set_ui_scale(-1.0);
        assert_close(settings.ui_scale, 0.75);
        settings.set_ui_scale(f32::NAN);
        assert_close(settings.ui_scale, 1.0);
        settings.set_parallax_percent(255);
        assert_eq!(settings.parallax_percent, 100);
        settings.set_parallax_percent(0);
        assert_eq!(settings.parallax_percent, 0);
        settings.set_cursor_colors(Color::BLACK, Color::TRANSPARENT);
        settings.audio.set_master_volume(-1.0);
        settings.audio.set_sound_volume(1.5);
        settings.audio.set_music_volume(0.25);
        settings.audio.set_ambient_volume(f32::NAN);
        settings.ui_scale = 3.0;
        settings.parallax_percent = 105;
        let loaded = settings.sanitized();
        assert_close(loaded.ui_scale, 2.0);
        assert_eq!(loaded.parallax_percent, 100);
        assert_eq!(loaded.cursor_color, Color::BLACK);
        assert_eq!(loaded.cursor_border_color, Color::TRANSPARENT);
        assert_close(loaded.audio.master_volume, 0.0);
        assert_close(loaded.audio.sound_volume, 1.0);
        assert_close(loaded.audio.music_volume, 0.25);
        assert_close(loaded.audio.ambient_volume, 0.7);
    }

    #[test]
    fn defaults_are_valid() {
        let mut settings = Settings::new();
        let defaults = settings.clone();
        settings.validate();
        assert_eq!(settings, defaults);
        assert_eq!(settings.input_mode, InputMode::Auto);
        assert_close(settings.touch_opacity, DEFAULT_TOUCH_OPACITY);
        assert_eq!(settings.language, DEFAULT_LANGUAGE);
    }

    #[test]
    fn graphics_clamp_resolution_fps_and_render_scale() {
        let mut graphics = GraphicsSettings {
            fullscreen: true,
            vsync: false,
            width: 1,
            height: 100_000,
            frame_rate_limit: 1,
            render_scale: 100.0,
        };
        graphics.sanitize();
        assert!(graphics.fullscreen);
        assert!(!graphics.vsync);
        assert_eq!(graphics.width, MIN_RESOLUTION_WIDTH);
        assert_eq!(graphics.height, MAX_RESOLUTION_HEIGHT);
        assert_eq!(graphics.frame_rate_limit, MIN_FRAME_RATE_LIMIT);
        assert_close(graphics.render_scale, MAX_RENDER_SCALE);

        graphics.frame_rate_limit = u32::MAX;
        graphics.render_scale = -5.0;
        graphics.sanitize();
        assert_eq!(graphics.frame_rate_limit, MAX_FRAME_RATE_LIMIT);
        assert_close(graphics.render_scale, MIN_RENDER_SCALE);

        graphics.render_scale = f32::NAN;
        graphics.sanitize();
        assert_close(graphics.render_scale, 1.0);
    }

    #[test]
    fn audio_and_controls_clamp() {
        let mut audio = AudioSettings {
            master_volume: 5.0,
            music_volume: -2.0,
            sound_volume: f32::INFINITY,
            ambient_volume: f32::NAN,
            muted: true,
        };
        audio.sanitize();
        assert_close(audio.master_volume, 1.0);
        assert_close(audio.music_volume, 0.0);
        assert_close(audio.sound_volume, 0.8);
        assert_close(audio.ambient_volume, 0.7);
        assert!(audio.muted);

        let mut controls = ControlsSettings {
            mouse_sensitivity: 0.0,
            deadzone: 10.0,
            auto_fire: false,
            aim_assist: false,
            haptic_feedback: false,
        };
        controls.sanitize();
        assert_close(controls.mouse_sensitivity, MIN_MOUSE_SENSITIVITY);
        assert_close(controls.deadzone, MAX_CONTROL_DEADZONE);
        assert!(!controls.auto_fire);
        assert!(!controls.aim_assist);
        assert!(!controls.haptic_feedback);

        controls.mouse_sensitivity = f32::NAN;
        controls.deadzone = -1.0;
        controls.sanitize();
        assert_close(controls.mouse_sensitivity, 1.0);
        assert_close(controls.deadzone, 0.0);
    }

    #[test]
    fn settings_validate_normalizes_opacity_language_and_preserves_mode() {
        let mut settings = Settings {
            input_mode: InputMode::Touch,
            touch_opacity: 9.0,
            language: "  \tzh-Hans\u{0007}  ".to_string(),
            ..Settings::default()
        };
        settings.validate();
        assert_eq!(settings.input_mode, InputMode::Touch);
        assert_close(settings.touch_opacity, 1.0);
        assert_eq!(settings.language, "zh-Hans");

        settings.touch_opacity = -1.0;
        settings.language = "   ".to_string();
        settings.validate();
        assert_close(settings.touch_opacity, 0.0);
        assert_eq!(settings.language, DEFAULT_LANGUAGE);

        settings.touch_opacity = f32::NAN;
        settings.set_language(&"a".repeat(MAX_LANGUAGE_CHARS + 10));
        settings.validate();
        assert_close(settings.touch_opacity, DEFAULT_TOUCH_OPACITY);
        assert_eq!(settings.language.chars().count(), MAX_LANGUAGE_CHARS);

        settings.set_touch_opacity(0.4);
        assert_close(settings.touch_opacity, 0.4);
        settings.set_input_mode(InputMode::KeyboardMouse);
        assert_eq!(settings.input_mode, InputMode::KeyboardMouse);
    }

    #[test]
    fn sanitized_returns_corrected_copy_without_mutating_original() {
        let mut settings = Settings::default();
        settings.graphics.width = 10;
        settings.audio.master_volume = 3.0;
        settings.controls.deadzone = 2.0;
        settings.touch_opacity = 2.0;
        settings.language = "  ".to_string();

        let sanitized = settings.sanitized();
        assert_eq!(settings.graphics.width, 10);
        assert_close(settings.audio.master_volume, 3.0);
        assert_eq!(settings.language, "  ");

        assert_eq!(sanitized.graphics.width, MIN_RESOLUTION_WIDTH);
        assert_close(sanitized.audio.master_volume, 1.0);
        assert_close(sanitized.controls.deadzone, MAX_CONTROL_DEADZONE);
        assert_close(sanitized.touch_opacity, 1.0);
        assert_eq!(sanitized.language, DEFAULT_LANGUAGE);
    }
}
