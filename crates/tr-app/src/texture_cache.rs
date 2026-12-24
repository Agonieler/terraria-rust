//! Lazily decoded base mip levels for a single user-selected Content tree.

use crate::font_renderer::FontCache;
use std::collections::{HashMap, hash_map::Entry};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use tr_assets::xnb::{self, Asset};
use tr_core::{TileId, WallId};
use tr_render::software::RgbaImage;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Sheet {
    Background(u16),
    TreeTops(u16),
    TreeBranches(u16),
    Liquid(u16),
    Sun,
    Cloud(u16),
    Npc(u16),
    Item(u16),
    Projectile(u16),
    PlayerPart(u8, u8),
    PlayerHair(u16),
}

impl Sheet {
    fn file_name(self) -> String {
        match self {
            Self::Background(id) => format!("Background_{id}.xnb"),
            Self::TreeTops(id) => format!("Tree_Tops_{id}.xnb"),
            Self::TreeBranches(id) => format!("Tree_Branches_{id}.xnb"),
            Self::Liquid(id) => format!("Liquid_{id}.xnb"),
            Self::Sun => "Sun.xnb".into(),
            Self::Cloud(id) => format!("Cloud_{id}.xnb"),
            Self::Npc(id) => format!("NPC_{id}.xnb"),
            Self::Item(id) => format!("Item_{id}.xnb"),
            Self::Projectile(id) => format!("Projectile_{id}.xnb"),
            Self::PlayerPart(skin, part) => format!("Player_{skin}_{part}.xnb"),
            Self::PlayerHair(style) => format!("Player_Hair_{style}.xnb"),
        }
    }
}

pub struct TextureCache {
    images: PathBuf,
    tiles: HashMap<TileId, RgbaImage>,
    walls: HashMap<WallId, RgbaImage>,
    scenery: HashMap<Sheet, Option<RgbaImage>>,
    ui: HashMap<String, Option<RgbaImage>>,
    fonts: FontCache,
    digits: Option<HashMap<char, RgbaImage>>,
}

impl TextureCache {
    pub fn new(content_dir: impl AsRef<Path>) -> Self {
        Self {
            images: content_dir.as_ref().join("Images"),
            tiles: HashMap::new(),
            walls: HashMap::new(),
            scenery: HashMap::new(),
            ui: HashMap::new(),
            fonts: FontCache::new(content_dir),
            digits: None,
        }
    }

    pub fn content_dir(&self) -> &Path {
        self.images.parent().expect("Images has a content root")
    }

    pub fn font_cache(&mut self) -> &mut FontCache {
        &mut self.fonts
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

    // Cache absent optional sheets too. A missing water texture would
    // otherwise trigger a filesystem lookup for each wet cell every frame.
    fn scenery(&mut self, key: Sheet) -> Result<&RgbaImage> {
        let value = match self.scenery.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let value = match load(&self.images.join(key.file_name())) {
                    Ok(mut image) => {
                        if key == Sheet::Liquid(14) && image.height == 72 {
                            // The second half is a grayscale emission mask.
                            // Convert it once to white with coverage for the
                            // straight-alpha software compositor.
                            for pixel in
                                image.pixels[36 * image.width as usize * 4..].chunks_exact_mut(4)
                            {
                                let alpha = pixel[0];
                                pixel.copy_from_slice(&[255, 255, 255, alpha]);
                            }
                        }
                        Some(image)
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => None,
                    Err(e) => return Err(e),
                };
                entry.insert(value)
            }
        };
        value.as_ref().ok_or_else(|| ErrorKind::NotFound.into())
    }

    pub fn background(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Background(id))
    }

    pub fn tree_tops(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::TreeTops(id))
    }

    pub fn tree_branches(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::TreeBranches(id))
    }

    pub fn liquid(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Liquid(id))
    }

    pub fn sun(&mut self) -> Result<&RgbaImage> {
        self.scenery(Sheet::Sun)
    }

    pub fn cloud(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Cloud(id))
    }

    pub fn npc(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Npc(id))
    }

    pub fn item(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Item(id))
    }

    pub fn projectile(&mut self, id: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::Projectile(id))
    }

    pub fn player_part(&mut self, skin_variant: u8, part: u8) -> Result<&RgbaImage> {
        self.scenery(Sheet::PlayerPart(skin_variant, part))
    }

    pub fn player_hair(&mut self, style: u16) -> Result<&RgbaImage> {
        self.scenery(Sheet::PlayerHair(style))
    }

    /// A single image name without the directory or XNB extension.
    pub fn ui(&mut self, name: &str) -> Result<&RgbaImage> {
        if name.is_empty() || name.contains(['/', '\\', ':', '\0']) {
            return Err(Error::new(ErrorKind::InvalidInput, "invalid UI image name"));
        }
        self.ui_image(name)
    }

    /// An XNB path relative to Images, e.g. UI/PanelBorder.xnb or Mount_Bee.xnb.
    pub fn ui_path(&mut self, rel_path: &str) -> Result<&RgbaImage> {
        let Some(stem) = rel_path.strip_suffix(".xnb") else {
            return Err(ErrorKind::InvalidInput.into());
        };
        if stem.contains(['\\', ':', '\0'])
            || stem.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.ui_image(stem)
    }

    // Share hits and misses across ui(), ui_path() and the numbered sheets.
    fn ui_image(&mut self, stem: &str) -> Result<&RgbaImage> {
        if !self.ui.contains_key(stem) {
            let texture = match load(&self.images.join(format!("{stem}.xnb"))) {
                Ok(image) => Some(image),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            self.ui.insert(stem.to_owned(), texture);
        }
        self.ui[stem]
            .as_ref()
            .ok_or_else(|| ErrorKind::NotFound.into())
    }

    pub fn buff(&mut self, buff_id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Buff_{buff_id}"))
    }

    pub fn npc_head(&mut self, head_id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("NPC_Head_{head_id}"))
    }

    pub fn boss_head(&mut self, head_id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("NPC_Head_Boss_{head_id}"))
    }

    pub fn armor_head(&mut self, id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Armor_Head_{id}"))
    }

    pub fn armor_body(&mut self, id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Armor/Armor_{id}"))
    }

    pub fn armor_legs(&mut self, id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Armor_Legs_{id}"))
    }

    pub fn wings(&mut self, id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Wings_{id}"))
    }

    pub fn dust(&mut self) -> Result<&RgbaImage> {
        self.ui_image("Dust")
    }

    pub fn gore(&mut self, id: u16) -> Result<&RgbaImage> {
        self.ui_image(&format!("Gore_{id}"))
    }

    // Keep just the ten glyphs used for hotkeys and stacks. Item_Stack has
    // 159 pages in release 329. Image-only content packs can omit the font.
    pub(crate) fn stack_digits(&mut self) -> Result<&HashMap<char, RgbaImage>> {
        if self.digits.is_none() {
            let path = self.images.with_file_name("Fonts").join("Item_Stack.xnb");
            let mut digits = HashMap::new();
            match fs::read(&path) {
                Ok(bytes) => {
                    let asset = xnb::decode(&bytes).map_err(Error::other)?.asset;
                    let Asset::Font(font) = asset else {
                        return Err(Error::new(
                            ErrorKind::InvalidData,
                            "expected Item_Stack font",
                        ));
                    };
                    for page in font.pages {
                        for (ch, rect) in page.chars.into_iter().zip(page.glyphs) {
                            if ch.is_ascii_digit() {
                                let mut glyph = RgbaImage::new(rect.width, rect.height);
                                for y in 0..rect.height {
                                    for x in 0..rect.width {
                                        let i = (rect.y as u32 + y) * page.texture.width
                                            + rect.x as u32
                                            + x;
                                        let a = page.texture.mips[0][i as usize].a;
                                        glyph.blend_pixel(
                                            x as i32,
                                            y as i32,
                                            tr_core::Color::rgba(255, 255, 255, a),
                                        );
                                    }
                                }
                                digits.insert(ch, glyph);
                            }
                        }
                        if digits.len() == 10 {
                            break;
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            self.digits = Some(digits);
        }
        Ok(self.digits.as_ref().unwrap())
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
    Ok(straight_rgba(texture))
}

pub(crate) fn straight_rgba(texture: xnb::Texture2D) -> RgbaImage {
    // Consume one page at a time. Collecting same-sized RGBA arrays allows
    // Vec to reuse the decoded mip allocation, including for large fonts.
    let pixels = texture
        .mips
        .into_iter()
        .next()
        .expect("decoded base mip")
        .into_iter()
        .map(|color| {
            let [r, g, b, a] = color.to_rgba8();
            // XNA's content pipeline premultiplies color textures.
            let straight = |c: u8| match a {
                0 => 0,
                255 => c,
                _ => ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u8,
            };
            [straight(r), straight(g), straight(b), a]
        })
        .collect::<Vec<_>>()
        .into_flattened();
    RgbaImage {
        width: texture.width,
        height: texture.height,
        pixels,
    }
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
    fn relative_ui_paths_reject_traversal_and_share_cached_results() {
        let mut cache = TextureCache::new("unused");
        assert_eq!(cache.content_dir(), Path::new("unused"));
        for path in [
            "",
            "/Logo.xnb",
            "C:/Logo.xnb",
            "UI/../Logo.xnb",
            "./Logo.xnb",
            "UI//Logo.xnb",
            "UI\\Logo.xnb",
            "UI/.xnb",
            "Logo.png",
        ] {
            assert_eq!(
                cache.ui_path(path).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
        assert!(cache.ui("UI/PanelBorder").is_err());
        assert!(cache.ui.is_empty());
        assert_eq!(
            cache.ui_path("UI/missing.xnb").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert!(matches!(cache.ui.get("UI/missing"), Some(None)));
        // Even an unusable root cannot change a cached result.
        cache.images = PathBuf::from("invalid\0path");
        assert_eq!(
            cache.ui_path("UI/missing.xnb").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        cache.ui.insert("Buff_1".into(), Some(RgbaImage::new(3, 5)));
        assert_eq!(cache.buff(1).unwrap().width, 3);
        assert_eq!(cache.ui("Buff_1").unwrap().height, 5);
        assert_eq!(cache.ui_path("Buff_1.xnb").unwrap().height, 5);
        assert_eq!(cache.ui.len(), 2);
    }

    #[test]
    #[ignore = "requires the private 1.4.6.2 Content tree"]
    fn release_329_ui_and_equipment_sheets() {
        let mut cache =
            TextureCache::new("/home/antigravity/terraria_ref/1.4.6.2/data/noarch/game/Content");
        for path in [
            "Logo.xnb",
            "Logo2.xnb",
            "Inventory_Back.xnb",
            "Inventory_Back14.xnb",
            "UI/PanelBackground.xnb",
            "UI/PanelBorder.xnb",
            "UI/ButtonPlay.xnb",
            "UI/CharCreation/CategoryPanel.xnb",
            "UI/WorldCreation/IconSizeSmall.xnb",
            "UI/Bestiary/Icon_Rank_Light.xnb",
            "UI/Creative/Infinite_Powers.xnb",
            "UI/Achievements.xnb",
            "UI/Cursor_0.xnb",
            "Reforge.xnb",
            "Trash.xnb",
            "House_Banner_1.xnb",
            "Mount_Bee.xnb",
        ] {
            let sheet = cache
                .ui_path(path)
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(!sheet.bounds().is_empty());
        }
        assert!(!cache.buff(1).unwrap().bounds().is_empty());
        assert!(!cache.npc_head(1).unwrap().bounds().is_empty());
        assert!(!cache.boss_head(0).unwrap().bounds().is_empty());
        assert!(!cache.armor_head(1).unwrap().bounds().is_empty());
        assert!(!cache.armor_body(1).unwrap().bounds().is_empty());
        assert!(!cache.armor_legs(1).unwrap().bounds().is_empty());
        assert!(!cache.wings(1).unwrap().bounds().is_empty());
        assert!(!cache.dust().unwrap().bounds().is_empty());
        assert!(!cache.gore(1).unwrap().bounds().is_empty());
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
