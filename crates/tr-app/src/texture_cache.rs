//! Lazily decoded base mip levels for a single user-selected Content tree.

use std::collections::{HashMap, hash_map::Entry};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use tr_assets::xnb::{self, Asset};
use tr_core::{TileId, WallId};
use tr_render::software::RgbaImage;

pub struct TextureCache {
    images: PathBuf,
    tiles: HashMap<TileId, RgbaImage>,
    walls: HashMap<WallId, RgbaImage>,
}

impl TextureCache {
    pub fn new(content_dir: impl AsRef<Path>) -> Self {
        Self {
            images: content_dir.as_ref().join("Images"),
            tiles: HashMap::new(),
            walls: HashMap::new(),
        }
    }

    pub fn tile(&mut self, id: TileId) -> Result<&RgbaImage> {
        match self.tiles.entry(id) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                Ok(entry.insert(load(&self.images.join(format!("Tiles_{}.xnb", id.get())))?))
            }
        }
    }

    pub fn wall(&mut self, id: WallId) -> Result<&RgbaImage> {
        match self.walls.entry(id) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                Ok(entry.insert(load(&self.images.join(format!("Wall_{}.xnb", id.get())))?))
            }
        }
    }

    /// Unique decoded tile and wall sheets, respectively.
    pub fn counts(&self) -> (usize, usize) {
        (self.tiles.len(), self.walls.len())
    }
}

fn load(path: &Path) -> Result<RgbaImage> {
    fs::read(path)
        .and_then(|bytes| decode_texture(&bytes))
        .map_err(|e| Error::new(e.kind(), format!("{}: {e}", path.display())))
}

fn decode_texture(bytes: &[u8]) -> Result<RgbaImage> {
    let asset = xnb::decode(bytes)
        .map_err(|e| Error::new(ErrorKind::InvalidData, e))?
        .asset;
    let Asset::Texture(texture) = asset else {
        return Err(Error::new(ErrorKind::InvalidData, "expected Texture2D"));
    };
    let mut pixels = Vec::with_capacity(texture.mips[0].len() * 4);
    for color in &texture.mips[0] {
        let [r, g, b, a] = color.to_rgba8();
        // XNA's content pipeline premultiplies color textures.
        let straight = |c: u8| match a {
            0 => 0,
            255 => c,
            _ => ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u8,
        };
        pixels.extend_from_slice(&[straight(r), straight(g), straight(b), a]);
    }
    Ok(RgbaImage {
        width: texture.width,
        height: texture.height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_straight_rgba_from_synthetic_xnb() {
        let mut bytes = b"XNBw\x05\0\0\0\0\0\x01\x0fTexture2DReader".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 0, 0, 1]);
        for word in [0u32, 2, 1, 1, 8] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&[128, 64, 0, 128, 1, 2, 3, 255]);
        let length = bytes.len() as u32;
        bytes[6..10].copy_from_slice(&length.to_le_bytes());
        assert_eq!(
            decode_texture(&bytes).unwrap().pixels,
            [255, 128, 0, 128, 1, 2, 3, 255]
        );
        assert!(decode_texture(&bytes[1..]).is_err());
    }

    #[test]
    fn cached_sheets_layer_centered_wall_and_framed_half_brick() {
        use crate::renderer::render_world;
        use crate::world_bridge::WALL_ILLUMINANT;
        use tr_core::{Color, IVec2, Rect, Vec2};
        use tr_format::world::WorldHeader;
        use tr_render::Camera2D;
        use tr_sim::tiles::{Slope, WorldTiles, coating};

        let mut cache = TextureCache::new("unused");
        let tile = TileId::new(1).unwrap();
        let wall = WallId::new(1).unwrap();
        let mut atlas = RgbaImage::new(34, 16);
        atlas.fill_rect(Rect::new(18, 0, 16, 16), Color::rgb(255, 0, 0));
        cache.tiles.insert(tile, atlas);
        let mut background = RgbaImage::new(432, 144);
        background.fill_gradient(Color::WHITE, Color::WHITE);
        cache.walls.insert(wall, background);
        let mut world = WorldTiles::new(3, 3);
        let cell = world.get_mut(IVec2::new(1, 1)).unwrap();
        cell.active = Some(tile);
        cell.wall = Some(wall);
        cell.coatings = coating::ILLUMINANT | WALL_ILLUMINANT;
        cell.frame_x = 18;
        cell.slope = Slope::HalfBrick;
        let camera = Camera2D::new(Vec2::new(24., 24.), 1., Rect::new(0, 0, 48, 48));
        let header = WorldHeader {
            height: 1200,
            ..Default::default()
        };
        let image = render_world(&world, &header, camera, &mut cache).unwrap();
        let pixel = |x: usize, y: usize| {
            let i = (y * 48 + x) * 4;
            &image.pixels[i..i + 4]
        };
        assert_eq!(pixel(8, 8), [190, 190, 190, 255]);
        assert_eq!(pixel(39, 39), pixel(8, 8));
        assert_ne!(pixel(40, 40), pixel(8, 8));
        assert_eq!(pixel(16, 23), pixel(8, 8));
        assert_eq!(pixel(16, 24), [255, 0, 0, 255]);
        assert_eq!(cache.counts(), (1, 1));
    }
}
