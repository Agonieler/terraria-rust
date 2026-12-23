//! Parallax layer composition.

use tr_core::{Color, Vec2};

/// Visual sky biome palette selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Temperate forest.
    #[default]
    Forest,
    /// Sandy desert.
    Desert,
    /// Dense jungle.
    Jungle,
    /// Snow and ice.
    Snow,
    /// Ocean shoreline.
    Ocean,
    /// Corrupted purple landscape.
    Corruption,
    /// Crimson red landscape.
    Crimson,
    /// Hallowed pastel landscape.
    Hallow,
    /// Mushroom caverns.
    Mushroom,
}

/// Sky body active for the current half of the day cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkyBody {
    /// Daytime sun.
    Sun,
    /// Nighttime moon.
    Moon,
}

/// Top and bottom colors of the vertical sky gradient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkyGradient {
    /// Gradient color at the top of the sky.
    pub top: Color,
    /// Gradient color at the horizon.
    pub bottom: Color,
}

/// Vertical depth band used to transition background layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DepthLayer {
    /// Above the surface line.
    Surface,
    /// Below the surface line and above the rock line.
    Underground,
    /// Below the rock line and above the underworld line.
    Cavern,
    /// Below the underworld line.
    Underworld,
}

impl DepthLayer {
    /// All depth bands from highest to lowest.
    pub const ALL: [Self; 4] = [
        Self::Surface,
        Self::Underground,
        Self::Cavern,
        Self::Underworld,
    ];

    /// Dense index from `0` (surface) through `3` (underworld).
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Blend state for one parallax background band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParallaxLayer {
    /// Depth band represented by this descriptor.
    pub layer: DepthLayer,
    /// Horizontal and vertical parallax factors relative to camera movement.
    pub scroll_factor: Vec2,
    /// Smooth blend weight in `0.0..=1.0`; all four layers sum to one.
    pub opacity: f32,
}

impl ParallaxLayer {
    /// Screen-space drift for this layer at the given camera position.
    ///
    /// The offset is negative camera position scaled per axis, so distant
    /// layers with smaller factors drift more slowly than the foreground.
    pub fn offset(&self, camera_position: Vec2) -> Vec2 {
        Vec2::new(
            -camera_position.x * self.scroll_factor.x,
            -camera_position.y * self.scroll_factor.y,
        )
    }
}

/// Sky palette, time, biome, and depth thresholds for one frame.
///
/// `time` is a normalized phase of the active body's arc in `[0.0, 1.0)`,
/// wrapped with `rem_euclid`: `0.0` rises at the left horizon, `0.5` is the
/// zenith, and values approaching `1.0` set at the right horizon.
/// `surface_y`, `rock_y`, and `underworld_y` are world-space pixel heights,
/// ordered from shallowest to deepest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyState {
    /// Whether the sun (day) or moon (night) is the active body.
    pub day_time: bool,
    /// Normalized arc phase of the active body.
    pub time: f64,
    /// World pixel y where Surface transitions to Underground.
    pub surface_y: f32,
    /// World pixel y where Underground transitions to Cavern.
    pub rock_y: f32,
    /// World pixel y where Cavern transitions to Underworld.
    pub underworld_y: f32,
    /// Palette selector for the sky gradient.
    pub biome: Biome,
}

impl Default for SkyState {
    fn default() -> Self {
        Self {
            day_time: true,
            time: 0.5,
            surface_y: 0.0,
            rock_y: 1600.0,
            underworld_y: 3200.0,
            biome: Biome::Forest,
        }
    }
}

/// Half-height in pixels of each smooth depth-layer transition.
pub const TRANSITION_BAND_PX: f32 = 64.0;

const TWILIGHT_TOP: Color = Color::rgb(64, 82, 148);
const TWILIGHT_BOTTOM: Color = Color::rgb(238, 151, 98);

const PARALLAX_SCROLL: [Vec2; 4] = [
    Vec2::new(0.15, 0.05),
    Vec2::new(0.25, 0.10),
    Vec2::new(0.35, 0.15),
    Vec2::new(0.50, 0.20),
];

struct SkyPalette {
    day_top: Color,
    day_bottom: Color,
    night_top: Color,
    night_bottom: Color,
}

fn palette_for(biome: Biome) -> SkyPalette {
    match biome {
        Biome::Forest => SkyPalette {
            day_top: Color::rgb(86, 148, 232),
            day_bottom: Color::rgb(168, 210, 246),
            night_top: Color::rgb(8, 12, 38),
            night_bottom: Color::rgb(26, 34, 78),
        },
        Biome::Desert => SkyPalette {
            day_top: Color::rgb(118, 164, 222),
            day_bottom: Color::rgb(234, 208, 160),
            night_top: Color::rgb(16, 20, 46),
            night_bottom: Color::rgb(52, 44, 72),
        },
        Biome::Jungle => SkyPalette {
            day_top: Color::rgb(72, 150, 188),
            day_bottom: Color::rgb(152, 212, 178),
            night_top: Color::rgb(8, 24, 32),
            night_bottom: Color::rgb(20, 52, 56),
        },
        Biome::Snow => SkyPalette {
            day_top: Color::rgb(122, 174, 232),
            day_bottom: Color::rgb(214, 232, 250),
            night_top: Color::rgb(16, 24, 52),
            night_bottom: Color::rgb(48, 62, 96),
        },
        Biome::Ocean => SkyPalette {
            day_top: Color::rgb(62, 142, 226),
            day_bottom: Color::rgb(122, 202, 246),
            night_top: Color::rgb(6, 18, 48),
            night_bottom: Color::rgb(20, 44, 82),
        },
        Biome::Corruption => SkyPalette {
            day_top: Color::rgb(92, 82, 130),
            day_bottom: Color::rgb(162, 140, 190),
            night_top: Color::rgb(22, 16, 38),
            night_bottom: Color::rgb(48, 34, 72),
        },
        Biome::Crimson => SkyPalette {
            day_top: Color::rgb(132, 82, 110),
            day_bottom: Color::rgb(202, 140, 150),
            night_top: Color::rgb(36, 16, 30),
            night_bottom: Color::rgb(76, 34, 52),
        },
        Biome::Hallow => SkyPalette {
            day_top: Color::rgb(122, 172, 246),
            day_bottom: Color::rgb(236, 192, 242),
            night_top: Color::rgb(28, 24, 64),
            night_bottom: Color::rgb(72, 54, 110),
        },
        Biome::Mushroom => SkyPalette {
            day_top: Color::rgb(82, 122, 202),
            day_bottom: Color::rgb(152, 152, 242),
            night_top: Color::rgb(14, 18, 54),
            night_bottom: Color::rgb(40, 40, 100),
        },
    }
}

fn lerp_channel(a: u8, b: u8, t: f32) -> u8 {
    let start = f32::from(a);
    let value = start + (f32::from(b) - start) * t;
    if value.is_nan() {
        a
    } else {
        value.round().clamp(0.0, 255.0) as u8
    }
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    Color::rgba(
        lerp_channel(a.r, b.r, t),
        lerp_channel(a.g, b.g, t),
        lerp_channel(a.b, b.b, t),
        lerp_channel(a.a, b.a, t),
    )
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if value.is_nan() {
        return 0.0;
    }
    if !edge1.is_finite() || !edge0.is_finite() || edge1 <= edge0 {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl SkyState {
    /// Construct a sky state from explicit fields.
    pub const fn new(
        day_time: bool,
        time: f64,
        surface_y: f32,
        rock_y: f32,
        underworld_y: f32,
        biome: Biome,
    ) -> Self {
        Self {
            day_time,
            time,
            surface_y,
            rock_y,
            underworld_y,
            biome,
        }
    }

    /// Current arc phase wrapped into `[0.0, 1.0)`.
    pub fn normalized_time(&self) -> f32 {
        if self.time.is_finite() {
            let wrapped = self.time.rem_euclid(1.0) as f32;
            if wrapped >= 1.0 { 0.0 } else { wrapped }
        } else {
            0.0
        }
    }

    /// Active celestial body for this state.
    pub fn active_body(&self) -> SkyBody {
        if self.day_time {
            SkyBody::Sun
        } else {
            SkyBody::Moon
        }
    }

    /// Normalized arc position of the active body.
    ///
    /// `x` runs from `0.0` at the rising horizon to `1.0` at the setting
    /// horizon, and `y` is elevation above the horizon from `0.0` to `1.0`.
    pub fn arc_position(&self) -> Vec2 {
        let t = self.normalized_time();
        Vec2::new(t, (std::f32::consts::PI * t).sin())
    }

    /// Normalized arc position of the sun while `day_time` is true.
    pub fn sun_arc_position(&self) -> Option<Vec2> {
        self.day_time.then(|| self.arc_position())
    }

    /// Normalized arc position of the moon while `day_time` is false.
    pub fn moon_arc_position(&self) -> Option<Vec2> {
        (!self.day_time).then(|| self.arc_position())
    }

    /// Top and bottom sky gradient colors for the biome, body, and arc phase.
    pub fn sky_gradient(&self) -> SkyGradient {
        let palette = palette_for(self.biome);
        if self.day_time {
            let elevation = self.arc_position().y.clamp(0.0, 1.0);
            let twilight = ((1.0 - elevation) * 0.5).clamp(0.0, 1.0);
            SkyGradient {
                top: lerp_color(palette.day_top, TWILIGHT_TOP, twilight),
                bottom: lerp_color(palette.day_bottom, TWILIGHT_BOTTOM, twilight),
            }
        } else {
            SkyGradient {
                top: palette.night_top,
                bottom: palette.night_bottom,
            }
        }
    }

    /// Sky gradient color at the top of the view.
    pub fn top_color(&self) -> Color {
        self.sky_gradient().top
    }

    /// Sky gradient color at the horizon.
    pub fn bottom_color(&self) -> Color {
        self.sky_gradient().bottom
    }

    /// Discrete depth band for a camera world y position.
    pub fn depth_layer(&self, camera_y: f32) -> DepthLayer {
        if camera_y.is_nan() || camera_y < self.surface_y {
            DepthLayer::Surface
        } else if camera_y < self.rock_y {
            DepthLayer::Underground
        } else if camera_y < self.underworld_y {
            DepthLayer::Cavern
        } else {
            DepthLayer::Underworld
        }
    }

    /// Smooth blend weights ordered as Surface, Underground, Cavern, Underworld.
    pub fn layer_opacities(&self, camera_y: f32) -> [f32; 4] {
        let band = TRANSITION_BAND_PX;
        let below_surface = smoothstep(self.surface_y - band, self.surface_y + band, camera_y);
        let below_rock = smoothstep(self.rock_y - band, self.rock_y + band, camera_y);
        let below_underworld =
            smoothstep(self.underworld_y - band, self.underworld_y + band, camera_y);

        let surface = 1.0 - below_surface;
        let underground = below_surface * (1.0 - below_rock);
        let cavern = below_surface * below_rock * (1.0 - below_underworld);
        let underworld = below_surface * below_rock * below_underworld;
        [surface, underground, cavern, underworld]
    }

    /// Parallax descriptors for the four depth bands at `camera_y`.
    ///
    /// All four descriptors are returned; `opacity` fades between adjacent
    /// bands within [`TRANSITION_BAND_PX`] of each threshold.
    pub fn parallax_layers(&self, camera_y: f32) -> [ParallaxLayer; 4] {
        let opacities = self.layer_opacities(camera_y);
        DepthLayer::ALL.map(|layer| ParallaxLayer {
            layer,
            scroll_factor: PARALLAX_SCROLL[layer.index()],
            opacity: opacities[layer.index()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn sample_sky() -> SkyState {
        SkyState::new(true, 0.5, 100.0, 300.0, 500.0, Biome::Forest)
    }

    #[test]
    fn arc_position_tracks_normalized_phase_and_wraps() {
        let mut sky = sample_sky();

        sky.time = 0.0;
        let rising = sky.arc_position();
        assert_close(rising.x, 0.0);
        assert_close(rising.y, 0.0);

        sky.time = 0.5;
        let zenith = sky.arc_position();
        assert_close(zenith.x, 0.5);
        assert_close(zenith.y, 1.0);

        sky.time = 0.25;
        let quarter = sky.arc_position();
        assert_close(quarter.x, 0.25);
        assert_close(quarter.y, std::f32::consts::FRAC_1_SQRT_2);

        sky.time = -0.5;
        let wrapped = sky.arc_position();
        assert_close(wrapped.x, 0.5);
        assert_close(wrapped.y, 1.0);

        sky.time = 2.25;
        let wrapped_positive = sky.arc_position();
        assert_close(wrapped_positive.x, 0.25);

        sky.time = f64::NAN;
        let invalid = sky.arc_position();
        assert_close(invalid.x, 0.0);
        assert_close(invalid.y, 0.0);
    }

    #[test]
    fn sun_and_moon_positions_follow_day_time() {
        let mut sky = sample_sky();
        sky.time = 0.25;
        assert_eq!(sky.active_body(), SkyBody::Sun);
        assert!(sky.sun_arc_position().is_some());
        assert!(sky.moon_arc_position().is_none());

        sky.day_time = false;
        assert_eq!(sky.active_body(), SkyBody::Moon);
        assert!(sky.sun_arc_position().is_none());
        assert!(sky.moon_arc_position().is_some());
    }

    #[test]
    fn gradient_uses_day_palette_at_noon_and_night_palette_at_night() {
        let palette = palette_for(Biome::Forest);
        let mut sky = sample_sky();
        sky.time = 0.5;

        let noon = sky.sky_gradient();
        assert_eq!(noon.top, palette.day_top);
        assert_eq!(noon.bottom, palette.day_bottom);
        assert_eq!(sky.top_color(), palette.day_top);
        assert_eq!(sky.bottom_color(), palette.day_bottom);

        sky.day_time = false;
        let night = sky.sky_gradient();
        assert_eq!(night.top, palette.night_top);
        assert_eq!(night.bottom, palette.night_bottom);

        sky.day_time = true;
        sky.time = 0.0;
        let twilight = sky.sky_gradient();
        assert_ne!(twilight.top, palette.day_top);
        assert_ne!(twilight.bottom, palette.day_bottom);
    }

    #[test]
    fn biomes_select_distinct_gradients() {
        let mut forest = sample_sky();
        forest.time = 0.5;
        let mut desert = forest;
        desert.biome = Biome::Desert;
        let mut snow = forest;
        snow.biome = Biome::Snow;

        assert_ne!(forest.top_color(), desert.top_color());
        assert_ne!(forest.bottom_color(), desert.bottom_color());
        assert_ne!(forest.top_color(), snow.top_color());
        assert_eq!(snow.bottom_color(), palette_for(Biome::Snow).day_bottom);
    }

    #[test]
    fn depth_layer_classifies_thresholds() {
        let sky = sample_sky();
        assert_eq!(sky.depth_layer(-10.0), DepthLayer::Surface);
        assert_eq!(sky.depth_layer(99.999), DepthLayer::Surface);
        assert_eq!(sky.depth_layer(100.0), DepthLayer::Underground);
        assert_eq!(sky.depth_layer(299.0), DepthLayer::Underground);
        assert_eq!(sky.depth_layer(300.0), DepthLayer::Cavern);
        assert_eq!(sky.depth_layer(499.0), DepthLayer::Cavern);
        assert_eq!(sky.depth_layer(500.0), DepthLayer::Underworld);
        assert_eq!(sky.depth_layer(5000.0), DepthLayer::Underworld);
        assert_eq!(sky.depth_layer(f32::NAN), DepthLayer::Surface);
    }

    #[test]
    fn layer_opacities_blend_smoothly_and_sum_to_one() {
        let sky = sample_sky();
        for y in [
            -100.0, 0.0, 36.0, 100.0, 164.0, 250.0, 300.0, 400.0, 500.0, 700.0,
        ] {
            let weights = sky.layer_opacities(y);
            assert!(weights.iter().all(|w| (0.0..=1.0).contains(w)));
            let sum: f32 = weights.iter().sum();
            assert_close(sum, 1.0);
        }

        assert_eq!(sky.layer_opacities(0.0), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(sky.layer_opacities(200.0), [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(sky.layer_opacities(400.0), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(sky.layer_opacities(700.0), [0.0, 0.0, 0.0, 1.0]);

        let at_surface = sky.layer_opacities(100.0);
        assert_close(at_surface[0], 0.5);
        assert_close(at_surface[1], 0.5);
        assert_close(at_surface[2], 0.0);
        assert_close(at_surface[3], 0.0);

        let at_rock = sky.layer_opacities(300.0);
        assert_close(at_rock[0], 0.0);
        assert_close(at_rock[1], 0.5);
        assert_close(at_rock[2], 0.5);
        assert_close(at_rock[3], 0.0);

        let at_underworld = sky.layer_opacities(500.0);
        assert_close(at_underworld[0], 0.0);
        assert_close(at_underworld[1], 0.0);
        assert_close(at_underworld[2], 0.5);
        assert_close(at_underworld[3], 0.5);

        assert_eq!(sky.layer_opacities(f32::NAN), [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn parallax_descriptors_follow_depth_order_and_offsets() {
        let sky = sample_sky();

        let surface = sky.parallax_layers(0.0);
        assert_eq!(
            surface.map(|layer| layer.layer),
            [
                DepthLayer::Surface,
                DepthLayer::Underground,
                DepthLayer::Cavern,
                DepthLayer::Underworld,
            ]
        );
        assert_close(surface[0].opacity, 1.0);
        assert_close(surface[1].opacity, 0.0);
        assert_close(surface[0].scroll_factor.x, 0.15);
        assert_close(surface[0].scroll_factor.y, 0.05);
        assert_close(surface[3].scroll_factor.x, 0.50);

        let offset = surface[0].offset(Vec2::new(100.0, 200.0));
        assert_close(offset.x, -15.0);
        assert_close(offset.y, -10.0);

        let cavern = sky.parallax_layers(400.0);
        assert_close(cavern[2].opacity, 1.0);
        assert_eq!(cavern[2].layer, DepthLayer::Cavern);
        assert_eq!(cavern[2].layer.index(), 2);

        let underworld = sky.parallax_layers(700.0);
        assert_close(underworld[3].opacity, 1.0);
        assert_close(
            underworld.iter().map(|layer| layer.opacity).sum::<f32>(),
            1.0,
        );

        let scrolls =
            DepthLayer::ALL.map(|layer| sky.parallax_layers(0.0)[layer.index()].scroll_factor.x);
        assert!(scrolls.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn default_sky_state_is_noon_surface_forest() {
        let sky = SkyState::default();
        assert!(sky.day_time);
        assert_eq!(sky.active_body(), SkyBody::Sun);
        assert_close(sky.arc_position().y, 1.0);
        assert_eq!(sky.depth_layer(-1.0), DepthLayer::Surface);
        assert_eq!(sky.biome, Biome::Forest);
    }
}
