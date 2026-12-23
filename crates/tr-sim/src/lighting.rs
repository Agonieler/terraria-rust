//! Simulation light sources and propagation.
//!
//! Lighting is propagated deterministically with Terraria's classic
//! four-direction sweep over a windowed region of the tile world. Each cell
//! stores independent red, green, and blue channels in `0.0..=1.0`; channel
//! contributions merge with a component-wise maximum.

use alloc::vec;
use alloc::vec::Vec;
use tr_core::IVec2;

use crate::tiles::{LiquidKind, TileCell, WorldTiles};

/// An RGB light value with one floating-point channel per color component.
///
/// Values are normally in `0.0..=1.0`. Propagation and merging are
/// component-wise so colored sources can overlap and add independently.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RgbLight(
    /// Red, green, and blue channels in that order.
    pub [f32; 3],
);

impl RgbLight {
    /// No light in any channel.
    pub const BLACK: Self = Self([0.0, 0.0, 0.0]);

    /// Full intensity in every channel.
    pub const WHITE: Self = Self([1.0, 1.0, 1.0]);

    /// Construct a light value from red, green, and blue channels.
    pub const fn new(rgb: [f32; 3]) -> Self {
        Self(rgb)
    }

    /// The raw red, green, and blue channels.
    pub const fn channels(self) -> [f32; 3] {
        self.0
    }

    /// Brightest of the three channels.
    pub fn max_component(self) -> f32 {
        self.0[0].max(self.0[1]).max(self.0[2])
    }

    /// Component-wise maximum of two light values.
    pub fn max_merge(self, other: Self) -> Self {
        Self([
            self.0[0].max(other.0[0]),
            self.0[1].max(other.0[1]),
            self.0[2].max(other.0[2]),
        ])
    }

    /// Multiply every channel by `factor`.
    pub fn scale(self, factor: f32) -> Self {
        Self([self.0[0] * factor, self.0[1] * factor, self.0[2] * factor])
    }

    /// Multiply each channel by its matching channel in `factors`.
    fn scale_channels(self, factors: [f32; 3]) -> Self {
        Self([
            self.0[0] * factors[0],
            self.0[1] * factors[1],
            self.0[2] * factors[2],
        ])
    }

    /// Convert to eight-bit RGB, clamping each channel to `0.0..=1.0` and
    /// rounding to the nearest integer. NaN channels become zero.
    pub fn to_rgb8(self) -> [u8; 3] {
        self.0.map(|channel| {
            if channel.is_nan() {
                0
            } else {
                (channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            }
        })
    }
}

impl From<[f32; 3]> for RgbLight {
    fn from(rgb: [f32; 3]) -> Self {
        Self(rgb)
    }
}

impl From<RgbLight> for [f32; 3] {
    fn from(light: RgbLight) -> Self {
        light.0
    }
}

/// Warm orange light emitted by a placed torch.
pub const TORCH_LIGHT: RgbLight = RgbLight([1.0, 0.75, 0.40]);
/// Reddish glow emitted by lava.
pub const LAVA_LIGHT: RgbLight = RgbLight([1.0, 0.32, 0.08]);
/// Violet glow emitted by shimmer.
pub const SHIMMER_LIGHT: RgbLight = RgbLight([0.68, 0.38, 1.0]);

/// Tile ID of the standard torch.
const TORCH_TILE_ID: u16 = 4;

/// Supplies tile light emission and opacity queries for lighting propagation.
pub trait LightEmitter {
    /// Light emitted by the tile, wall, or liquid in `cell`.
    fn tile_light(&self, cell: &TileCell) -> RgbLight;

    /// Whether `cell` strongly attenuates light passing through it.
    fn blocks_light(&self, cell: &TileCell) -> bool;
}

/// Default emitter: torches, lava, and shimmer glow; solid non-actuated tiles
/// block light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefaultLightEmitter;

impl LightEmitter for DefaultLightEmitter {
    fn tile_light(&self, cell: &TileCell) -> RgbLight {
        let mut light = RgbLight::BLACK;
        if cell.active.is_some_and(|tile| tile.get() == TORCH_TILE_ID) {
            light = light.max_merge(TORCH_LIGHT);
        }
        match cell.liquid_kind {
            LiquidKind::Lava => light = light.max_merge(LAVA_LIGHT),
            LiquidKind::Shimmer => light = light.max_merge(SHIMMER_LIGHT),
            _ => {}
        }
        light
    }

    fn blocks_light(&self, cell: &TileCell) -> bool {
        if cell.actuated {
            return false;
        }
        cell.active.is_some_and(|tile| tile.get() != TORCH_TILE_ID)
    }
}

/// Decay factors and sweep settings for [`LightGrid::compute`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightConfig {
    /// Per-tile multiplicative decay in air.
    pub air_decay: f32,
    /// Per-tile multiplicative decay when entering a light-blocking tile.
    pub solid_decay: f32,
    /// Per-channel multiplicative decay when entering water. The blue channel
    /// starts at `1.015`, capped by `.min(0.99)` so it stays below unity.
    pub water_decay: [f32; 3],
    /// Candidate light whose brightest channel is below this value is not
    /// propagated into a neighbor.
    pub min_threshold: f32,
    /// Number of complete four-direction sweep passes.
    pub passes: u8,
}

impl Default for LightConfig {
    fn default() -> Self {
        Self {
            air_decay: 0.91,
            solid_decay: 0.56,
            water_decay: [0.88, 0.96, 1.015_f32.min(0.99)],
            min_threshold: 0.0185,
            passes: 2,
        }
    }
}

/// A windowed grid of RGB light values covering a rectangle of world tiles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightGrid {
    /// World tile coordinate of the top-left grid sample.
    pub origin: IVec2,
    /// Grid width in tiles.
    pub width: u32,
    /// Grid height in tiles.
    pub height: u32,
    /// Row-major light values, `width * height` entries for a well-formed
    /// grid.
    pub values: Vec<RgbLight>,
}

impl LightGrid {
    /// Allocate a black light grid covering `width` by `height` tiles starting
    /// at world coordinate `origin`.
    pub fn new(origin: IVec2, width: u32, height: u32) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        Self {
            origin,
            width,
            height,
            values: vec![RgbLight::BLACK; count],
        }
    }

    /// Reset every stored light value to black.
    pub fn clear(&mut self) {
        self.values.fill(RgbLight::BLACK);
    }

    /// Map a world tile coordinate to its row-major index, if inside both the
    /// window and the allocated value buffer.
    fn world_index(&self, world_pos: IVec2) -> Option<usize> {
        let local_x = i64::from(world_pos.x) - i64::from(self.origin.x);
        let local_y = i64::from(world_pos.y) - i64::from(self.origin.y);
        let local_x = u32::try_from(local_x).ok()?;
        let local_y = u32::try_from(local_y).ok()?;
        if local_x >= self.width || local_y >= self.height {
            return None;
        }
        let index = (local_y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(local_x as usize)?;
        (index < self.values.len()).then_some(index)
    }

    /// Merge a dynamic light source into the cell at `world_pos`.
    ///
    /// Out-of-window positions are ignored. The value becomes a seed for the
    /// next [`Self::compute`] call; it is merged with any existing light there.
    pub fn add_dynamic_light(&mut self, world_pos: IVec2, color: RgbLight) {
        let Some(index) = self.world_index(world_pos) else {
            return;
        };
        if let Some(slot) = self.values.get_mut(index) {
            *slot = slot.max_merge(color);
        }
    }

    /// Compute tile, sky, and dynamic lighting and propagate it across the
    /// window.
    ///
    /// Existing entries are preserved as seed contributions (such as dynamic
    /// lights added with [`Self::add_dynamic_light`]). Call [`Self::clear`]
    /// before rebuilding a window from scratch.
    pub fn compute<E: LightEmitter>(
        &mut self,
        world: &WorldTiles,
        emitter: &E,
        sky_color: RgbLight,
        surface_y: i32,
        config: &LightConfig,
    ) {
        let width = self.width as usize;
        let height = self.height as usize;
        let Some(required) = width.checked_mul(height) else {
            return;
        };
        if self.values.len() != required {
            self.values.resize(required, RgbLight::BLACK);
        }
        if width == 0 || height == 0 {
            return;
        }

        let origin = self.origin;
        let mut decays = vec![[config.air_decay; 3]; required];
        let mut sky_open = vec![true; width];
        let empty = TileCell::empty();

        for y in 0..height {
            let world_y = local_to_world(origin.y, y);
            let above_surface = world_y < surface_y;
            let row = y * width;
            for (x, sky_open_x) in sky_open.iter_mut().enumerate() {
                let world_x = local_to_world(origin.x, x);
                let pos = IVec2::new(world_x, world_y);
                let index = row + x;
                let cell = world.get(pos).unwrap_or(&empty);
                let blocks = emitter.blocks_light(cell);

                let mut seed = self.values[index].max_merge(emitter.tile_light(cell));
                if above_surface && *sky_open_x && cell.wall.is_none() && !blocks {
                    seed = seed.max_merge(sky_color);
                } else if above_surface && (cell.wall.is_some() || blocks) {
                    // A wall or solid tile stops direct sunlight for cells
                    // further down the same column.
                    *sky_open_x = false;
                }
                self.values[index] = seed;

                decays[index] = if blocks {
                    [config.solid_decay; 3]
                } else if cell.liquid_kind == LiquidKind::Water {
                    config.water_decay
                } else {
                    [config.air_decay; 3]
                };
            }
        }

        let min_threshold = config.min_threshold;
        for _ in 0..config.passes {
            // Left to right.
            for y in 0..height {
                let row = y * width;
                for x in 1..width {
                    let index = row + x;
                    let source = self.values[index - 1];
                    relax_cell(
                        &mut self.values[index],
                        source,
                        decays[index],
                        min_threshold,
                    );
                }
            }

            // Right to left.
            for y in 0..height {
                let row = y * width;
                for x in (0..width - 1).rev() {
                    let index = row + x;
                    let source = self.values[index + 1];
                    relax_cell(
                        &mut self.values[index],
                        source,
                        decays[index],
                        min_threshold,
                    );
                }
            }

            // Top to bottom.
            for y in 1..height {
                let row = y * width;
                let previous_row = row - width;
                for x in 0..width {
                    let index = row + x;
                    let source = self.values[previous_row + x];
                    relax_cell(
                        &mut self.values[index],
                        source,
                        decays[index],
                        min_threshold,
                    );
                }
            }

            // Bottom to top.
            for y in (0..height - 1).rev() {
                let row = y * width;
                let next_row = row + width;
                for x in 0..width {
                    let index = row + x;
                    let source = self.values[next_row + x];
                    relax_cell(
                        &mut self.values[index],
                        source,
                        decays[index],
                        min_threshold,
                    );
                }
            }
        }
    }

    /// Read the light value at a world tile coordinate.
    ///
    /// Positions outside the window return [`RgbLight::BLACK`].
    pub fn sample(&self, world_pos: IVec2) -> RgbLight {
        self.world_index(world_pos)
            .and_then(|index| self.values.get(index).copied())
            .unwrap_or(RgbLight::BLACK)
    }
}

fn local_to_world(origin: i32, local: usize) -> i32 {
    i32::try_from(local).map_or(i32::MAX, |offset| origin.saturating_add(offset))
}

fn relax_cell(target: &mut RgbLight, source: RgbLight, decay: [f32; 3], min_threshold: f32) {
    let candidate = source.scale_channels(decay);
    if candidate.max_component() < min_threshold {
        return;
    }
    *target = target.max_merge(candidate);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{TileId, WallId};

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn wall(id: u16) -> WallId {
        WallId::new(id).unwrap()
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_light_close(actual: RgbLight, expected: RgbLight) {
        for (channel, (got, want)) in actual.0.into_iter().zip(expected.0).enumerate() {
            assert!(
                (got - want).abs() <= 1e-4,
                "channel {channel}: expected {want}, got {got}"
            );
        }
    }

    #[test]
    fn rgb_light_helpers_merge_scale_and_quantize() {
        assert_close(RgbLight::BLACK.max_component(), 0.0);
        assert_close(RgbLight::WHITE.max_component(), 1.0);

        let mixed = RgbLight([0.8, 0.2, 0.1]).max_merge(RgbLight([0.1, 0.9, 0.5]));
        assert_light_close(mixed, RgbLight([0.8, 0.9, 0.5]));

        let scaled = RgbLight([0.5, 0.25, 1.0]).scale(0.5);
        assert_light_close(scaled, RgbLight([0.25, 0.125, 0.5]));

        assert_eq!(RgbLight::new([0.0, 0.0, 0.0]).channels(), [0.0, 0.0, 0.0]);
        assert_eq!(RgbLight::BLACK.to_rgb8(), [0, 0, 0]);
        assert_eq!(RgbLight::WHITE.to_rgb8(), [255, 255, 255]);
        assert_eq!(RgbLight([0.5, 0.25, 1.5]).to_rgb8(), [128, 64, 255]);
        assert_eq!(RgbLight([-1.0, f32::NAN, 0.0]).to_rgb8(), [0, 0, 0]);
    }

    #[test]
    fn default_config_matches_reference_decays() {
        let config = LightConfig::default();
        assert_close(config.air_decay, 0.91);
        assert_close(config.solid_decay, 0.56);
        assert_close(config.water_decay[0], 0.88);
        assert_close(config.water_decay[1], 0.96);
        assert_close(config.water_decay[2], 0.99);
        assert_close(config.min_threshold, 0.0185);
        assert_eq!(config.passes, 2);
    }

    #[test]
    fn default_emitter_reports_sources_and_blocking() {
        let emitter = DefaultLightEmitter;
        let empty = TileCell::empty();
        assert_light_close(emitter.tile_light(&empty), RgbLight::BLACK);
        assert!(!emitter.blocks_light(&empty));

        let torch = TileCell {
            active: Some(tile(TORCH_TILE_ID)),
            ..TileCell::empty()
        };
        let torch_light = emitter.tile_light(&torch);
        assert!(torch_light.0[0] > torch_light.0[1]);
        assert!(torch_light.0[1] > torch_light.0[2]);
        assert!(torch_light.0[2] > 0.0);
        assert!(!emitter.blocks_light(&torch));

        let solid = TileCell {
            active: Some(tile(1)),
            ..TileCell::empty()
        };
        assert!(emitter.blocks_light(&solid));
        let mut actuated = solid;
        actuated.actuated = true;
        assert!(!emitter.blocks_light(&actuated));

        let mut lava = TileCell::empty();
        lava.liquid_kind = LiquidKind::Lava;
        lava.liquid_amount = 255;
        let lava_light = emitter.tile_light(&lava);
        assert!(lava_light.0[0] > lava_light.0[1]);
        assert!(lava_light.0[1] > lava_light.0[2]);

        let mut shimmer = TileCell::empty();
        shimmer.liquid_kind = LiquidKind::Shimmer;
        shimmer.liquid_amount = 255;
        let shimmer_light = emitter.tile_light(&shimmer);
        assert!(shimmer_light.0[2] > shimmer_light.0[0]);
        assert!(shimmer_light.0[0] > shimmer_light.0[1]);
    }

    #[test]
    fn skylight_fills_exposed_sky_and_walls_block_direct_sunlight() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let sky = RgbLight([1.0, 0.85, 0.7]);

        let world = WorldTiles::new(5, 8);
        let mut grid = LightGrid::new(IVec2::new(0, 0), 5, 8);
        grid.compute(&world, &emitter, sky, 5, &config);

        for y in 0..5 {
            for x in 0..5 {
                assert_light_close(grid.sample(IVec2::new(x, y)), sky);
            }
        }

        // Below the surface there is no direct sky, only decayed propagation.
        let below = grid.sample(IVec2::new(2, 5));
        assert!(below.max_component() < sky.max_component());
        assert_close(below.0[0], sky.0[0] * config.air_decay);

        // A wall blocks direct sky in its cell. With a one-tile-wide window,
        // the cell only receives decayed light from the cell above.
        let mut wall_world = WorldTiles::new(1, 8);
        assert!(wall_world.set_wall(IVec2::new(0, 2), Some(wall(1))));
        let mut wall_grid = LightGrid::new(IVec2::new(0, 0), 1, 8);
        wall_grid.compute(&wall_world, &emitter, sky, 5, &config);
        assert_light_close(wall_grid.sample(IVec2::new(0, 1)), sky);
        let walled = wall_grid.sample(IVec2::new(0, 2));
        assert!(walled.max_component() < sky.max_component());
        assert_close(walled.0[0], sky.0[0] * config.air_decay);
    }

    #[test]
    fn solid_blocks_attenuate_shadow_and_actuated_blocks_do_not() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let sky = RgbLight::BLACK;

        // Isolate a torch in a 1-wide column: torch at y=2, inspect y=4.
        let mut open_world = WorldTiles::new(1, 7);
        open_world.set_tile(IVec2::new(0, 2), tile(TORCH_TILE_ID));
        let mut open_grid = LightGrid::new(IVec2::new(0, 0), 1, 7);
        open_grid.compute(&open_world, &emitter, sky, -100, &config);
        let open_light = open_grid.sample(IVec2::new(0, 4));

        let mut shadow_world = open_world.clone();
        shadow_world.set_tile(IVec2::new(0, 3), tile(1));
        let mut shadow_grid = LightGrid::new(IVec2::new(0, 0), 1, 7);
        shadow_grid.compute(&shadow_world, &emitter, sky, -100, &config);
        let shadowed = shadow_grid.sample(IVec2::new(0, 4));

        assert!(shadowed.max_component() > 0.0);
        assert!(shadowed.max_component() < open_light.max_component());
        // One path step changed from air decay to solid decay.
        assert_close(
            shadowed.0[0] / open_light.0[0],
            config.solid_decay / config.air_decay,
        );

        // The block itself receives strongly attenuated light.
        let in_block = shadow_grid.sample(IVec2::new(0, 3));
        let open_block_cell = open_grid.sample(IVec2::new(0, 3));
        assert!(open_block_cell.0[0] > 0.0);
        assert_close(
            in_block.0[0] / open_block_cell.0[0],
            config.solid_decay / config.air_decay,
        );

        // Actuating the block restores the open path.
        let mut actuated_world = shadow_world;
        actuated_world.get_mut(IVec2::new(0, 3)).unwrap().actuated = true;
        let mut actuated_grid = LightGrid::new(IVec2::new(0, 0), 1, 7);
        actuated_grid.compute(&actuated_world, &emitter, sky, -100, &config);
        assert_light_close(actuated_grid.sample(IVec2::new(0, 4)), open_light);
    }

    #[test]
    fn lava_and_shimmer_emit_colored_light() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();

        let mut lava_world = WorldTiles::new(3, 3);
        lava_world.set_liquid(IVec2::new(1, 1), LiquidKind::Lava, 255);
        let mut lava_grid = LightGrid::new(IVec2::new(0, 0), 3, 3);
        lava_grid.compute(&lava_world, &emitter, RgbLight::BLACK, -100, &config);
        assert_light_close(lava_grid.sample(IVec2::new(1, 1)), LAVA_LIGHT);
        assert_light_close(
            lava_grid.sample(IVec2::new(2, 1)),
            LAVA_LIGHT.scale(config.air_decay),
        );

        let mut shimmer_world = WorldTiles::new(3, 3);
        shimmer_world.set_liquid(IVec2::new(1, 1), LiquidKind::Shimmer, 255);
        let mut shimmer_grid = LightGrid::new(IVec2::new(0, 0), 3, 3);
        shimmer_grid.compute(&shimmer_world, &emitter, RgbLight::BLACK, -100, &config);
        assert_light_close(shimmer_grid.sample(IVec2::new(1, 1)), SHIMMER_LIGHT);
        assert_light_close(
            shimmer_grid.sample(IVec2::new(2, 1)),
            SHIMMER_LIGHT.scale(config.air_decay),
        );
    }

    #[test]
    fn torch_point_light_has_symmetric_falloff() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let mut world = WorldTiles::new(15, 15);
        world.set_tile(IVec2::new(7, 7), tile(TORCH_TILE_ID));

        let mut grid = LightGrid::new(IVec2::new(0, 0), 15, 15);
        grid.compute(&world, &emitter, RgbLight::BLACK, -100, &config);

        let center = grid.sample(IVec2::new(7, 7));
        assert_light_close(center, TORCH_LIGHT);

        // Adjacent cells receive exactly one air-decay step.
        let right1 = grid.sample(IVec2::new(8, 7));
        assert_light_close(right1, TORCH_LIGHT.scale(config.air_decay));

        for d in 1..6 {
            let right = grid.sample(IVec2::new(7 + d, 7));
            let left = grid.sample(IVec2::new(7 - d, 7));
            let down = grid.sample(IVec2::new(7, 7 + d));
            let up = grid.sample(IVec2::new(7, 7 - d));
            assert_light_close(right, left);
            assert_light_close(down, up);
            assert_light_close(right, down);
            assert_light_close(
                grid.sample(IVec2::new(7 + d, 7 + d)),
                grid.sample(IVec2::new(7 - d, 7 - d)),
            );
            assert_light_close(
                grid.sample(IVec2::new(7 + d, 7 - d)),
                grid.sample(IVec2::new(7 - d, 7 + d)),
            );
        }

        // Brightness decreases monotonically with distance until thresholded.
        let near = grid.sample(IVec2::new(8, 7)).max_component();
        let far = grid.sample(IVec2::new(12, 7)).max_component();
        assert!(far < near);
        assert_light_close(grid.sample(IVec2::new(15, 7)), RgbLight::BLACK);
    }

    #[test]
    fn colored_channels_merge_component_wise() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let world = WorldTiles::new(9, 5);

        let mut grid = LightGrid::new(IVec2::new(0, 0), 9, 5);
        let red = RgbLight([0.8, 0.0, 0.0]);
        let blue = RgbLight([0.0, 0.3, 0.9]);
        grid.add_dynamic_light(IVec2::new(2, 2), red);
        grid.add_dynamic_light(IVec2::new(4, 2), blue);
        grid.compute(&world, &emitter, RgbLight::BLACK, -100, &config);

        let center = grid.sample(IVec2::new(3, 2));
        assert_close(center.0[0], red.0[0] * config.air_decay);
        assert_close(center.0[1], blue.0[1] * config.air_decay);
        assert_close(center.0[2], blue.0[2] * config.air_decay);

        // Channels do not bleed into each other.
        let red_cell = grid.sample(IVec2::new(2, 2));
        assert_close(red_cell.0[0], red.0[0]);
        assert_close(red_cell.0[1], blue.0[1] * config.air_decay.powi(2));
        assert_close(red_cell.0[2], blue.0[2] * config.air_decay.powi(2));
    }

    #[test]
    fn dynamic_entity_light_merges_and_propagates() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let world = WorldTiles::new(7, 7);
        let light = RgbLight([0.4, 0.7, 1.0]);

        let mut grid = LightGrid::new(IVec2::new(0, 0), 7, 7);
        grid.add_dynamic_light(IVec2::new(3, 3), light);
        grid.add_dynamic_light(IVec2::new(3, 3), RgbLight([0.9, 0.1, 0.2]));
        assert_light_close(grid.sample(IVec2::new(3, 3)), RgbLight([0.9, 0.7, 1.0]));

        grid.compute(&world, &emitter, RgbLight::BLACK, -100, &config);
        assert_light_close(grid.sample(IVec2::new(3, 3)), RgbLight([0.9, 0.7, 1.0]));
        let neighbor = grid.sample(IVec2::new(4, 3));
        assert_light_close(neighbor, RgbLight([0.9, 0.7, 1.0]).scale(config.air_decay));

        grid.clear();
        assert_light_close(grid.sample(IVec2::new(3, 3)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(4, 3)), RgbLight::BLACK);
    }

    #[test]
    fn water_decays_channels_independently() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let mut world = WorldTiles::new(3, 1);
        world.set_tile(IVec2::new(0, 0), tile(TORCH_TILE_ID));
        assert!(world.set_liquid(IVec2::new(1, 0), LiquidKind::Water, 255));

        let mut grid = LightGrid::new(IVec2::new(0, 0), 3, 1);
        grid.compute(&world, &emitter, RgbLight::BLACK, -100, &config);
        let wet = grid.sample(IVec2::new(1, 0));
        for channel in 0..3 {
            assert_close(
                wet.0[channel],
                TORCH_LIGHT.0[channel] * config.water_decay[channel],
            );
        }
        let beyond = grid.sample(IVec2::new(2, 0));
        for channel in 0..3 {
            assert_close(
                beyond.0[channel],
                TORCH_LIGHT.0[channel] * config.water_decay[channel] * config.air_decay,
            );
        }
    }

    #[test]
    fn out_of_bounds_access_is_safe_and_black() {
        let emitter = DefaultLightEmitter;
        let config = LightConfig::default();
        let world = WorldTiles::new(4, 4);

        // Negative-origin window overlapping part of the world.
        let mut grid = LightGrid::new(IVec2::new(-2, -2), 4, 4);
        grid.add_dynamic_light(IVec2::new(100, 100), RgbLight::WHITE);
        grid.add_dynamic_light(IVec2::new(i32::MIN, i32::MAX), RgbLight::WHITE);
        grid.add_dynamic_light(IVec2::new(0, 0), RgbLight([0.5, 0.0, 0.0]));
        grid.compute(&world, &emitter, RgbLight::BLACK, -100, &config);

        assert_close(grid.sample(IVec2::new(0, 0)).0[0], 0.5);
        assert_light_close(grid.sample(IVec2::new(-3, 0)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(2, 0)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(0, -3)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(0, 2)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(0, i32::MIN)), RgbLight::BLACK);
        assert_light_close(grid.sample(IVec2::new(i32::MAX, i32::MAX)), RgbLight::BLACK);

        // Degenerate zero-sized grids are safe.
        let mut empty = LightGrid::new(IVec2::new(0, 0), 0, 0);
        empty.add_dynamic_light(IVec2::new(0, 0), RgbLight::WHITE);
        empty.compute(&world, &emitter, RgbLight::WHITE, 0, &config);
        assert_light_close(empty.sample(IVec2::new(0, 0)), RgbLight::BLACK);

        // A window larger than the world treats missing cells as empty air.
        let mut oversized = LightGrid::new(IVec2::new(0, 0), 6, 6);
        oversized.compute(&world, &emitter, RgbLight::BLACK, -100, &config);
        assert_light_close(oversized.sample(IVec2::new(5, 5)), RgbLight::BLACK);
    }
}
