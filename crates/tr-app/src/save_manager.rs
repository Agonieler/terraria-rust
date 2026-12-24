//! Cross-platform Desktop and Android save manager for player/world profiles,
//! atomic writes with `.bak` rotation, and `Content/` discovery/validation.
//!
//! All filesystem work lives here; codecs stay in `tr-format`. Environment
//! overrides take precedence over platform defaults.

#![forbid(unsafe_code)]

use crate::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};
use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use tr_core::{Color, TILE_COUNT};
use tr_format::player::{Appearance, Colors, InventoryItem, PlayerFile, Stats};
use tr_format::world::{
    Bestiary, Chest, ChestSlot, Footer, Liquid, Npcs, SECTIONS, TileIds, TileRun, World,
    WorldHeader,
};
use tr_sim::catalog::GameCatalog;
use tr_sim::tiles::{LiquidKind, Slope, TileCell, coating};
use tr_sim::worldgen::{self, EvilKind, GeneratedWorld, WorldGenConfig};
use tr_ui::menus::{
    CharacterCreateState, CharacterSummary, Difficulty, WorldCreateState,
    WorldSize as MenuWorldSize, WorldSummary,
};

const REQUIRED_CONTENT_IMAGES: [&str; 3] = ["Tiles_0.xnb", "Wall_1.xnb", "Inventory_Back.xnb"];

const ITEM_FLEDGLING_WINGS: i32 = 4934;
const CHARACTER_STARTER_CLASSIC: [(i32, u16); 3] = [(3507, 1), (3509, 1), (3506, 1)];
const CHARACTER_STARTER_JOURNEY: [(i32, u16); 6] = [
    (3507, 1),
    (3509, 1),
    (3506, 1),
    (ITEM_FLEDGLING_WINGS, 1),
    (50, 1),
    (8, 20),
];

/// Metadata for a decoded player `.plr` save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPlayerInfo {
    pub name: String,
    pub path: PathBuf,
    pub max_life: i32,
    pub max_mana: i32,
    pub difficulty: u8,
}

/// Metadata for a decoded world `.wld` save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWorldInfo {
    pub name: String,
    pub path: PathBuf,
    pub width: i32,
    pub height: i32,
    pub seed: String,
    pub is_crimson: bool,
    pub game_mode: i32,
    pub hardmode: bool,
}

/// Result of checking a candidate Terraria `Content/` directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentValidation {
    pub valid: bool,
    pub missing: Vec<String>,
    pub image_count: usize,
    pub sound_count: usize,
}

/// Resolved local save/profile locations for one installation or device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePaths {
    pub root: PathBuf,
    pub players_dir: PathBuf,
    pub worlds_dir: PathBuf,
    pub mods_dir: PathBuf,
    pub content_dir: Option<PathBuf>,
}

/// Full save manager backed by real `.plr` and `.wld` files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveManager {
    pub paths: ProfilePaths,
}

/// Convert a save root or profile paths into profile paths for [`SaveManager::new`].
pub trait IntoSavePaths {
    fn into_save_paths(self) -> ProfilePaths;
}

impl IntoSavePaths for ProfilePaths {
    fn into_save_paths(self) -> ProfilePaths {
        self
    }
}

impl IntoSavePaths for SaveManager {
    fn into_save_paths(self) -> ProfilePaths {
        self.paths
    }
}

impl IntoSavePaths for PathBuf {
    fn into_save_paths(self) -> ProfilePaths {
        ProfilePaths::from_root(self)
    }
}

impl IntoSavePaths for &Path {
    fn into_save_paths(self) -> ProfilePaths {
        ProfilePaths::from_root(self.to_path_buf())
    }
}

impl IntoSavePaths for &PathBuf {
    fn into_save_paths(self) -> ProfilePaths {
        ProfilePaths::from_root(self.clone())
    }
}

impl IntoSavePaths for String {
    fn into_save_paths(self) -> ProfilePaths {
        ProfilePaths::from_root(self)
    }
}

impl IntoSavePaths for &str {
    fn into_save_paths(self) -> ProfilePaths {
        ProfilePaths::from_root(self)
    }
}

impl SaveManager {
    /// Build a manager from profile paths or a save root.
    pub fn new(paths: impl IntoSavePaths) -> Self {
        Self {
            paths: paths.into_save_paths(),
        }
    }

    /// Build a manager beneath `root`.
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self::new(ProfilePaths::from_root(root))
    }

    /// Build a manager from resolved platform default paths.
    pub fn default_platform() -> Self {
        Self::new(ProfilePaths::default_platform())
    }

    /// Borrow the underlying profile paths.
    pub fn paths(&self) -> &ProfilePaths {
        &self.paths
    }

    /// Directory for installed mod packages and their enabled state.
    pub fn mods_dir(&self) -> &Path {
        &self.paths.mods_dir
    }

    /// Ensure `Players/`, `Worlds/` and `Mods/` exist.
    pub fn ensure_dirs(&self) -> io::Result<()> {
        self.paths.ensure_dirs()
    }

    /// List decoded player metadata.
    pub fn list_players(&self) -> io::Result<Vec<SavedPlayerInfo>> {
        self.paths.list_players()
    }

    /// List decoded world metadata.
    pub fn list_worlds(&self) -> io::Result<Vec<SavedWorldInfo>> {
        self.paths.list_worlds()
    }

    /// Save a player atomically beneath `Players/`.
    pub fn save_player_atomic(
        &self,
        file: &PlayerFile,
        filename_stem: &str,
    ) -> io::Result<PathBuf> {
        self.paths.save_player_atomic(file, filename_stem)
    }

    /// Save a world atomically beneath `Worlds/`.
    pub fn save_world_atomic(&self, world: &World, filename_stem: &str) -> io::Result<PathBuf> {
        self.paths.save_world_atomic(world, filename_stem)
    }

    /// Decode a `.plr` from disk.
    pub fn load_player(path: &Path) -> io::Result<PlayerFile> {
        load_player(path)
    }

    /// Decode a `.wld` from disk.
    pub fn load_world(path: &Path) -> io::Result<World> {
        load_world(path)
    }

    /// Read every real `Players/*.plr` into a UI [`CharacterSummary`].
    pub fn list_character_summaries(&self) -> io::Result<Vec<CharacterSummary>> {
        list_character_summaries_for(&self.paths)
    }

    /// Read every real `Worlds/*.wld` header into a UI [`WorldSummary`].
    pub fn list_world_summaries(&self) -> io::Result<Vec<WorldSummary>> {
        list_world_summaries_for(&self.paths)
    }

    /// Create a real release-329 `.plr` character from UI form state.
    pub fn create_character(&self, req: &CharacterCreateState) -> io::Result<PathBuf> {
        create_character_for(&self.paths, req)
    }

    /// Generate a world with authentic dimensions from `req` and report progress.
    pub fn create_world_with_progress<F: FnMut(f32, &str)>(
        &self,
        req: &WorldCreateState,
        on_progress: F,
    ) -> io::Result<PathBuf> {
        let (width, height) =
            tr_ui::menus::world_dimensions(req.size_idx).map_err(|e| io_invalid(e.to_string()))?;
        self.create_world_sized(req, width, height, on_progress)
    }

    /// Generate a world with explicit dimensions (useful for fast tests/headless previews).
    pub fn create_world_sized<F: FnMut(f32, &str)>(
        &self,
        req: &WorldCreateState,
        width: u32,
        height: u32,
        on_progress: F,
    ) -> io::Result<PathBuf> {
        create_world_sized_for(&self.paths, req, width, height, on_progress)
    }

    /// Generate and save a world using authentic dimensions from `req`.
    pub fn create_world(&self, req: &WorldCreateState) -> io::Result<PathBuf> {
        self.create_world_with_progress(req, |_, _| {})
    }

    /// Delete a `.plr` and its `.bak`, `.tmp`, and `.fav` sidecars.
    pub fn delete_player(&self, path: &Path) -> io::Result<()> {
        delete_save_for(path)
    }

    /// Delete a `.wld` and its `.bak`, `.tmp`, and `.fav` sidecars.
    pub fn delete_world(&self, path: &Path) -> io::Result<()> {
        delete_save_for(path)
    }

    /// Rename the internal character name and save under the sanitized filename.
    pub fn rename_player(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        rename_player_for(path, new_name)
    }

    /// Rename the internal world name/header/footer and save under the sanitized filename.
    pub fn rename_world(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        rename_world_for(path, new_name)
    }

    /// Toggle the favorite flag for a `.plr` or `.wld` save and return the new value.
    pub fn toggle_favorite(&self, path: &Path) -> io::Result<bool> {
        toggle_favorite_for(path)
    }
}

impl From<ProfilePaths> for SaveManager {
    fn from(paths: ProfilePaths) -> Self {
        Self { paths }
    }
}

impl Default for SaveManager {
    fn default() -> Self {
        Self::default_platform()
    }
}

impl Deref for SaveManager {
    type Target = ProfilePaths;

    fn deref(&self) -> &Self::Target {
        &self.paths
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

impl ProfilePaths {
    /// Build profile paths beneath `root`.
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let local_content = root.join("Content");
        let content_dir = if local_content.is_dir() {
            Some(local_content)
        } else {
            discover_content_dir(None)
        };
        let players_dir = root.join("Players");
        let worlds_dir = root.join("Worlds");
        let mods_dir = root.join("Mods");
        Self {
            root,
            players_dir,
            worlds_dir,
            mods_dir,
            content_dir,
        }
    }

    /// Resolve the platform default save root.
    ///
    /// Precedence: `TERRARIA_RUST_HOME`, Android's
    /// `ANDROID_EXTERNAL_FILES_DIR`, Android app storage, Linux `XDG_DATA_HOME`, Linux `HOME`,
    /// then the current directory as a last resort.
    pub fn default_platform() -> Self {
        let root = if let Some(root) = env_path("TERRARIA_RUST_HOME") {
            root
        } else if let Some(android_files) = env_path("ANDROID_EXTERNAL_FILES_DIR") {
            android_files
        } else if cfg!(target_os = "android") {
            PathBuf::from("/sdcard/Android/data/org.terrariarust.app/files")
        } else if let Some(xdg) = env_path("XDG_DATA_HOME") {
            xdg.join("terraria-rust")
        } else if let Some(home) = env_path("HOME") {
            home.join(".local/share/terraria-rust")
        } else if let Some(profile) = env_path("USERPROFILE") {
            profile.join("AppData/Roaming/terraria-rust")
        } else {
            env::current_dir()
                .map(|cwd| cwd.join(".terraria-rust"))
                .unwrap_or_else(|_| PathBuf::from(".terraria-rust"))
        };
        Self::from_root(root)
    }

    /// Create `Players/`, `Worlds/` and `Mods/` if they do not already exist.
    pub fn ensure_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(&self.players_dir)?;
        fs::create_dir_all(&self.worlds_dir)?;
        fs::create_dir_all(&self.mods_dir)
    }

    /// Scan `Players/*.plr`, skipping corrupt files, and return sorted metadata.
    pub fn list_players(&self) -> io::Result<Vec<SavedPlayerInfo>> {
        let entries = match fs::read_dir(&self.players_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut players = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            if !path.is_file() || !has_extension(&path, "plr") {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(player) = PlayerFile::decode(&bytes) else {
                continue;
            };
            players.push(SavedPlayerInfo {
                name: player.name,
                path,
                max_life: player.stats.max_life,
                max_mana: player.stats.max_mana,
                difficulty: player.difficulty,
            });
        }
        players.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.path.cmp(&right.path))
        });
        Ok(players)
    }

    /// Encrypt and atomically save a `.plr`, rotating an existing file to `.bak`.
    pub fn save_player_atomic(
        &self,
        file: &PlayerFile,
        filename_stem: &str,
    ) -> io::Result<PathBuf> {
        self.ensure_dirs()?;
        let stem = sanitize_filename_stem_with_fallback(filename_stem, "player");
        let path = self.players_dir.join(format!("{stem}.plr"));
        let bytes = file.encode()?;
        atomic_write_with_backup(&path, &bytes)?;
        Ok(path)
    }

    /// Decode a `.plr` from disk.
    pub fn load_player(path: &Path) -> io::Result<PlayerFile> {
        load_player(path)
    }

    /// Scan `Worlds/*.wld`, skipping corrupt files, and return sorted metadata.
    pub fn list_worlds(&self) -> io::Result<Vec<SavedWorldInfo>> {
        let entries = match fs::read_dir(&self.worlds_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut worlds = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            if !path.is_file() || !has_extension(&path, "wld") {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(world) = World::decode(&bytes) else {
                continue;
            };
            worlds.push(SavedWorldInfo {
                name: world.header.name,
                path,
                width: world.header.width,
                height: world.header.height,
                seed: world.header.seed,
                is_crimson: world.header.crimson,
                game_mode: world.header.game_mode,
                hardmode: world.header.hardmode,
            });
        }
        worlds.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.path.cmp(&right.path))
        });
        Ok(worlds)
    }

    /// Encode and atomically save a `.wld`, rotating an existing file to `.bak`.
    pub fn save_world_atomic(&self, world: &World, filename_stem: &str) -> io::Result<PathBuf> {
        self.ensure_dirs()?;
        let stem = sanitize_filename_stem_with_fallback(filename_stem, "world");
        let path = self.worlds_dir.join(format!("{stem}.wld"));
        let bytes = world.encode()?;
        atomic_write_with_backup(&path, &bytes)?;
        Ok(path)
    }

    /// Decode a `.wld` from disk.
    pub fn load_world(path: &Path) -> io::Result<World> {
        load_world(path)
    }

    /// Read every real `Players/*.plr` into a UI [`CharacterSummary`].
    pub fn list_character_summaries(&self) -> io::Result<Vec<CharacterSummary>> {
        list_character_summaries_for(self)
    }

    /// Read every real `Worlds/*.wld` header into a UI [`WorldSummary`].
    pub fn list_world_summaries(&self) -> io::Result<Vec<WorldSummary>> {
        list_world_summaries_for(self)
    }

    /// Create a real release-329 `.plr` character from UI form state.
    pub fn create_character(&self, req: &CharacterCreateState) -> io::Result<PathBuf> {
        create_character_for(self, req)
    }

    /// Generate a world with authentic dimensions from `req` and report progress.
    pub fn create_world_with_progress<F: FnMut(f32, &str)>(
        &self,
        req: &WorldCreateState,
        on_progress: F,
    ) -> io::Result<PathBuf> {
        let (width, height) =
            tr_ui::menus::world_dimensions(req.size_idx).map_err(|e| io_invalid(e.to_string()))?;
        self.create_world_sized(req, width, height, on_progress)
    }

    /// Generate a world with explicit dimensions (useful for fast tests/headless previews).
    pub fn create_world_sized<F: FnMut(f32, &str)>(
        &self,
        req: &WorldCreateState,
        width: u32,
        height: u32,
        on_progress: F,
    ) -> io::Result<PathBuf> {
        create_world_sized_for(self, req, width, height, on_progress)
    }

    /// Generate and save a world using authentic dimensions from `req`.
    pub fn create_world(&self, req: &WorldCreateState) -> io::Result<PathBuf> {
        self.create_world_with_progress(req, |_, _| {})
    }

    /// Delete a save and its `.bak`, `.tmp`, and `.fav` sidecars.
    pub fn delete_player(&self, path: &Path) -> io::Result<()> {
        delete_save_for(path)
    }

    /// Delete a save and its `.bak`, `.tmp`, and `.fav` sidecars.
    pub fn delete_world(&self, path: &Path) -> io::Result<()> {
        delete_save_for(path)
    }

    /// Rename the internal character name and save under the sanitized filename.
    pub fn rename_player(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        rename_player_for(path, new_name)
    }

    /// Rename the internal world name/header/footer and save under the sanitized filename.
    pub fn rename_world(&self, path: &Path, new_name: &str) -> io::Result<PathBuf> {
        rename_world_for(path, new_name)
    }

    /// Toggle the favorite flag for a `.plr` or `.wld` save and return the new value.
    pub fn toggle_favorite(&self, path: &Path) -> io::Result<bool> {
        toggle_favorite_for(path)
    }
}

fn io_invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn validate_save_name(name: &str, max_chars: usize) -> io::Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(io_invalid("name cannot be empty"));
    }
    if trimmed.chars().count() > max_chars {
        return Err(io_invalid("name is too long"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(io_invalid("name contains a control character"));
    }
    Ok(trimmed.to_owned())
}

fn rgb(color: Color) -> [u8; 3] {
    [color.r, color.g, color.b]
}

fn favorite_sidecar(path: &Path) -> PathBuf {
    path_with_suffix(path, ".fav")
}

fn alternate_favorite_sidecar(path: &Path) -> Option<PathBuf> {
    let alternate = path.with_extension("fav");
    let primary = favorite_sidecar(path);
    (alternate != primary).then_some(alternate)
}

fn read_favorite_sidecar(path: &Path) -> io::Result<Option<bool>> {
    let primary = favorite_sidecar(path);
    match fs::read(&primary) {
        Ok(bytes) => return Ok(Some(parse_favorite_marker(&bytes))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(alternate) = alternate_favorite_sidecar(path) {
        match fs::read(alternate) {
            Ok(bytes) => return Ok(Some(parse_favorite_marker(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn remove_favorite_markers(path: &Path) -> io::Result<()> {
    let primary = favorite_sidecar(path);
    remove_if_exists(&primary)?;
    remove_if_exists(&path_with_suffix(&primary, ".tmp"))?;
    if let Some(alternate) = alternate_favorite_sidecar(path) {
        remove_if_exists(&alternate)?;
        remove_if_exists(&path_with_suffix(&alternate, ".tmp"))?;
    }
    Ok(())
}

fn parse_favorite_marker(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return true;
    };
    let trimmed = text.trim();
    !(trimmed == "0" || trimmed.eq_ignore_ascii_case("false"))
}

fn write_favorite_sidecar(path: &Path, favorite: bool) -> io::Result<()> {
    let sidecar = favorite_sidecar(path);
    if let Some(parent) = sidecar.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path_with_suffix(&sidecar, ".tmp");
    fs::write(&temp, if favorite { b"1" } else { b"0" })?;
    if let Err(error) = fs::rename(&temp, &sidecar) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

fn effective_favorite(path: &Path, metadata_favorite: bool) -> bool {
    match read_favorite_sidecar(path) {
        Ok(Some(value)) => value,
        _ => metadata_favorite,
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn cleanup_sidecars(path: &Path) -> io::Result<()> {
    for suffix in [".bak", ".tmp", ".fav"] {
        remove_if_exists(&path_with_suffix(path, suffix))?;
    }
    let alternate = path.with_extension("fav");
    if alternate != favorite_sidecar(path) {
        remove_if_exists(&alternate)?;
    }
    Ok(())
}

fn delete_save_for(path: &Path) -> io::Result<()> {
    remove_if_exists(path)?;
    cleanup_sidecars(path)
}

fn list_character_summaries_for(paths: &ProfilePaths) -> io::Result<Vec<CharacterSummary>> {
    let entries = match fs::read_dir(&paths.players_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut summaries = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if !path.is_file() || !has_extension(&path, "plr") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(player) = PlayerFile::decode(&bytes) else {
            continue;
        };
        let favorite = effective_favorite(&path, player.metadata.is_favorite());
        summaries.push(character_summary(&path, &player, favorite));
    }
    summaries.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.path_hint.cmp(&right.path_hint))
    });
    Ok(summaries)
}

fn character_summary(path: &Path, player: &PlayerFile, favorite: bool) -> CharacterSummary {
    CharacterSummary {
        favorite,
        cloud: false,
        name: player.name.clone(),
        max_life: u32::try_from(player.stats.max_life.max(0)).unwrap_or(0),
        max_mana: u32::try_from(player.stats.max_mana.max(0)).unwrap_or(0),
        difficulty: Difficulty::from_index(player.difficulty).unwrap_or_default(),
        path_hint: path.to_string_lossy().into_owned(),
    }
}

fn list_world_summaries_for(paths: &ProfilePaths) -> io::Result<Vec<WorldSummary>> {
    let entries = match fs::read_dir(&paths.worlds_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut summaries = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if !path.is_file() || !has_extension(&path, "wld") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(world) = World::decode(&bytes) else {
            continue;
        };
        let favorite = effective_favorite(&path, world.metadata.is_favorite());
        summaries.push(world_summary(&path, &world, favorite));
    }
    summaries.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.path_hint.cmp(&right.path_hint))
    });
    Ok(summaries)
}

fn world_summary(path: &Path, world: &World, favorite: bool) -> WorldSummary {
    let width = u32::try_from(world.header.width.max(0)).unwrap_or(0);
    let height = u32::try_from(world.header.height.max(0)).unwrap_or(0);
    let game_mode = u8::try_from(world.header.game_mode).unwrap_or(u8::MAX);
    WorldSummary {
        seed: world.header.seed.clone(),
        favorite,
        size: summary_world_size(width, height),
        name: world.header.name.clone(),
        width,
        height,
        evil_is_crimson: world.header.crimson,
        difficulty: Difficulty::from_index(game_mode).unwrap_or_default(),
        hardmode: world.header.hardmode,
        path_hint: path.to_string_lossy().into_owned(),
    }
}

fn summary_world_size(width: u32, height: u32) -> MenuWorldSize {
    if width <= 4200 && height <= 1200 {
        MenuWorldSize::Small
    } else if width <= 6400 && height <= 1800 {
        MenuWorldSize::Medium
    } else {
        MenuWorldSize::Large
    }
}

fn create_character_for(paths: &ProfilePaths, req: &CharacterCreateState) -> io::Result<PathBuf> {
    req.validate().map_err(|e| io_invalid(e.to_string()))?;
    let name = validate_save_name(&req.name, 20)?;
    let starter = if req.difficulty == Difficulty::Journey {
        &CHARACTER_STARTER_JOURNEY[..]
    } else {
        &CHARACTER_STARTER_CLASSIC[..]
    };
    let mut inventory = [InventoryItem::default(); 58];
    for (slot, &(item_id, stack)) in starter.iter().enumerate() {
        inventory[slot] = InventoryItem {
            item_id,
            stack: i32::from(stack),
            prefix: 0,
            favorite: false,
        };
    }
    let player = PlayerFile {
        name: name.clone(),
        difficulty: req.difficulty.as_index(),
        appearance: Appearance {
            hair_style: i32::from(req.hair_style),
            hair_dye: 0,
            team: 0,
            hidden_accessories: 0,
            hidden_equipment: 0,
            skin_variant: req.clothing_style,
        },
        stats: Stats {
            life: 100,
            max_life: 100,
            mana: 20,
            max_mana: 20,
            ..Stats::default()
        },
        colors: Colors {
            hair: rgb(req.hair_color),
            skin: rgb(req.skin_color),
            eyes: rgb(req.eye_color),
            shirt: rgb(req.shirt_color),
            undershirt: rgb(req.undershirt_color),
            pants: rgb(req.pants_color),
            shoes: rgb(req.shoe_color),
        },
        inventory,
        ..PlayerFile::default()
    };
    let path = paths.save_player_atomic(&player, &name)?;
    remove_favorite_markers(&path)?;
    Ok(path)
}

fn seed_from_text(text: &str) -> u64 {
    let trimmed = text.trim();
    if let Ok(value) = trimmed.parse::<u64>() {
        return value;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in trimmed.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

fn world_id_from_seed(seed: u64) -> i32 {
    let mixed = seed ^ seed.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
    let id = i32::try_from(mixed & 0x7fff_ffff).unwrap_or(1);
    id.max(1)
}

fn frame_important_table() -> [bool; TILE_COUNT] {
    let catalog = GameCatalog::starter_vanilla();
    let mut important = [false; TILE_COUNT];
    for tile in &catalog.tiles {
        important[tile.id.index()] = tile.frame_important;
    }
    important
}

fn slope_to_shape(slope: Slope) -> u8 {
    match slope {
        Slope::Full => 0,
        Slope::HalfBrick => 1,
        Slope::BottomLeft => 2,
        Slope::BottomRight => 3,
        Slope::TopLeft => 4,
        Slope::TopRight => 5,
    }
}

fn run_from_cell(cell: &TileCell, frame_important: &[bool; TILE_COUNT]) -> TileRun {
    let frame = cell
        .active
        .filter(|tile| frame_important[tile.index()])
        .map(|_| [cell.frame_x, cell.frame_y]);
    let tile_paint = cell
        .active
        .and_then(|_| (cell.tile_paint != 0).then_some(cell.tile_paint));
    let wall_paint = cell
        .wall
        .and_then(|_| (cell.wall_paint != 0).then_some(cell.wall_paint));
    let liquid = match cell.liquid_kind {
        LiquidKind::None => None,
        LiquidKind::Water => Some((Liquid::Water, cell.liquid_amount)),
        LiquidKind::Lava => Some((Liquid::Lava, cell.liquid_amount)),
        LiquidKind::Honey => Some((Liquid::Honey, cell.liquid_amount)),
        LiquidKind::Shimmer => Some((Liquid::Shimmer, cell.liquid_amount)),
    };
    TileRun {
        repeats: 0,
        ids: TileIds {
            tile: cell.active,
            wall: cell.wall,
        },
        frame,
        tile_paint,
        wall_paint,
        liquid,
        wires: cell.wires,
        shape: slope_to_shape(cell.slope),
        actuator: cell.actuator,
        inactive: cell.actuated,
        invisible_tile: cell.has_coating(coating::INVISIBLE),
        invisible_wall: cell.coatings & WALL_INVISIBLE != 0,
        fullbright_tile: cell.has_coating(coating::ILLUMINANT),
        fullbright_wall: cell.coatings & WALL_ILLUMINANT != 0,
        encoding: [0; 4],
    }
}

fn world_from_generated(
    name: &str,
    seed_text: &str,
    seed_value: u64,
    difficulty: Difficulty,
    evil_is_crimson: bool,
    generated: &GeneratedWorld,
) -> io::Result<World> {
    let width = generated.tiles.width();
    let height = generated.tiles.height();
    if width == 0 || height == 0 {
        return Err(io_invalid("generated world has zero dimensions"));
    }
    let width_i32 = i32::try_from(width).map_err(|_| io_invalid("world width too large"))?;
    let height_i32 = i32::try_from(height).map_err(|_| io_invalid("world height too large"))?;
    let id = world_id_from_seed(seed_value);
    let header = WorldHeader {
        name: name.to_owned(),
        seed: seed_text.to_owned(),
        id,
        right: width_i32.saturating_mul(16),
        bottom: height_i32.saturating_mul(16),
        width: width_i32,
        height: height_i32,
        game_mode: i32::from(difficulty.as_index()),
        crimson: evil_is_crimson,
        spawn: [generated.spawn.x, generated.spawn.y],
        surface: f64::from(generated.surface_y),
        rock_layer: f64::from(generated.rock_y),
        daytime: true,
        ..WorldHeader::default()
    };
    let important = frame_important_table();
    let cells = generated.tiles.cells();
    let mut columns = Vec::with_capacity(width);
    for x in 0..width {
        let mut column = Vec::new();
        let mut previous: Option<TileCell> = None;
        for y in 0..height {
            let cell = cells[y * width + x];
            if previous == Some(cell) {
                if let Some(last) = column.last_mut() {
                    let run: &mut TileRun = last;
                    run.repeats = run.repeats.saturating_add(1);
                }
            } else {
                column.push(run_from_cell(&cell, &important));
                previous = Some(cell);
            }
        }
        columns.push(column);
    }
    let mut chests = Vec::new();
    for structure in &generated.structures {
        for placed in &structure.chests {
            let slots = placed
                .loot
                .iter()
                .map(|entry| ChestSlot {
                    stack: i16::try_from(entry.count).unwrap_or(i16::MAX),
                    item_id: i32::from(entry.item_id.get()),
                    prefix: 0,
                })
                .collect();
            chests.push(Chest {
                x: placed.pos.x,
                y: placed.pos.y,
                name: String::new(),
                slots,
            });
        }
    }
    Ok(World {
        metadata: Default::default(),
        offsets: [0; SECTIONS.len()],
        frame_important: important,
        frame_padding: 0,
        header,
        columns,
        chests,
        signs: Vec::new(),
        npcs: Npcs::default(),
        entities: Vec::new(),
        plates: Vec::new(),
        rooms: Vec::new(),
        bestiary: Bestiary::default(),
        powers: Vec::new(),
        footer: Footer {
            valid: true,
            name: name.to_owned(),
            id,
        },
    })
}

fn create_world_sized_for<F: FnMut(f32, &str)>(
    paths: &ProfilePaths,
    req: &WorldCreateState,
    width: u32,
    height: u32,
    mut on_progress: F,
) -> io::Result<PathBuf> {
    req.validate().map_err(|e| io_invalid(e.to_string()))?;
    let name = validate_save_name(&req.name, 30)?;
    if !(1..=8400).contains(&width) || !(1..=2400).contains(&height) {
        return Err(io_invalid("world dimensions out of range"));
    }
    paths.ensure_dirs()?;
    let seed_text = req.seed.clone();
    let seed_value = seed_from_text(&seed_text);
    let evil_is_crimson = tr_ui::menus::resolve_evil_is_crimson(req.evil_mode, &seed_text, &name)
        .map_err(|e| io_invalid(e.to_string()))?;
    let evil = if evil_is_crimson {
        EvilKind::Crimson
    } else {
        EvilKind::Corruption
    };
    let size = tr_sim::worldgen::WorldSize::Custom { width, height };
    on_progress(0.05, "Generating terrain...");
    let generated = worldgen::generate_world(WorldGenConfig::new(seed_value, size, evil));
    on_progress(0.45, "Carving caverns...");
    let world = world_from_generated(
        &name,
        &seed_text,
        seed_value,
        req.difficulty,
        evil_is_crimson,
        &generated,
    )?;
    on_progress(0.62, "Growing trees...");
    on_progress(0.74, "Placing chests...");
    on_progress(0.86, "Settling liquids...");
    let bytes = world.encode()?;
    let stem = sanitize_filename_stem(&name);
    let path = paths.worlds_dir.join(format!("{stem}.wld"));
    atomic_write_with_backup(&path, &bytes)?;
    remove_favorite_markers(&path)?;
    on_progress(1.0, "Saving world...");
    Ok(path)
}

fn toggle_favorite_for(path: &Path) -> io::Result<bool> {
    let metadata_favorite = if has_extension(path, "plr") {
        load_player(path)?.metadata.is_favorite()
    } else if has_extension(path, "wld") {
        load_world(path)?.metadata.is_favorite()
    } else {
        return Err(io_invalid("unsupported save file extension"));
    };
    let sidecar_favorite = read_favorite_sidecar(path)?;
    let current = sidecar_favorite.unwrap_or(metadata_favorite);
    let next = !current;
    if next == metadata_favorite {
        remove_favorite_markers(path)?;
    } else {
        write_favorite_sidecar(path, next)?;
    }
    Ok(next)
}

fn finish_rename(source: &Path, destination: &Path, bytes: &[u8]) -> io::Result<()> {
    if source == destination {
        atomic_write_with_backup(destination, bytes)?;
        return Ok(());
    }
    atomic_write_with_backup(destination, bytes)?;
    let source_primary = favorite_sidecar(source);
    let source_marker = if source_primary.is_file() {
        Some(source_primary)
    } else {
        alternate_favorite_sidecar(source).filter(|alternate| alternate.is_file())
    };
    remove_favorite_markers(destination)?;
    if let Some(marker) = source_marker {
        fs::rename(marker, favorite_sidecar(destination))?;
    }
    remove_if_exists(source)?;
    for suffix in [".bak", ".tmp"] {
        remove_if_exists(&path_with_suffix(source, suffix))?;
    }
    remove_favorite_markers(source)?;
    Ok(())
}

fn rename_player_for(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let name = validate_save_name(new_name, 20)?;
    let mut player = load_player(path)?;
    player.name = name.clone();
    let bytes = player.encode()?;
    let stem = sanitize_filename_stem(&name);
    let parent = path.parent().unwrap_or(Path::new("."));
    let destination = parent.join(format!("{stem}.plr"));
    finish_rename(path, &destination, &bytes)?;
    Ok(destination)
}

fn rename_world_for(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let name = validate_save_name(new_name, 30)?;
    let mut world = load_world(path)?;
    world.header.name.clone_from(&name);
    world.footer.name.clone_from(&name);
    let bytes = world.encode()?;
    let stem = sanitize_filename_stem(&name);
    let parent = path.parent().unwrap_or(Path::new("."));
    let destination = parent.join(format!("{stem}.wld"));
    finish_rename(path, &destination, &bytes)?;
    Ok(destination)
}

/// Decode a `.plr` from `path`.
pub fn load_player(path: &Path) -> io::Result<PlayerFile> {
    let bytes = fs::read(path)?;
    PlayerFile::decode(&bytes)
}

/// Decode a `.wld` from `path`.
pub fn load_world(path: &Path) -> io::Result<World> {
    let bytes = fs::read(path)?;
    World::decode(&bytes)
}

/// Sanitize a caller-supplied filename stem into one portable path component.
///
/// Path separators and characters invalid on Windows are replaced with `_`.
/// Leading/trailing dots and whitespace are removed, empty results become
/// `"unnamed"`, and the stem is capped at 80 characters.
pub fn sanitize_filename_stem(stem: &str) -> String {
    sanitize_filename_stem_with_fallback(stem, "unnamed")
}

fn sanitize_filename_stem_with_fallback(stem: &str, fallback: &str) -> String {
    let mut replaced = String::with_capacity(stem.len());
    for character in stem.chars() {
        let mapped = match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        };
        replaced.push(mapped);
    }
    let trimmed = replaced
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .chars()
        .take(80)
        .collect::<String>();
    let cleaned = trimmed.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.to_string()
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(windows)]
fn rotate_backup(target: &Path, backup: &Path) -> io::Result<()> {
    match fs::remove_file(backup) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::rename(target, backup)
}

#[cfg(not(windows))]
fn rotate_backup(target: &Path, backup: &Path) -> io::Result<()> {
    fs::rename(target, backup)
}

fn atomic_write_with_backup(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path_with_suffix(target, ".tmp");
    let backup = path_with_suffix(target, ".bak");

    let write_result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }

    let had_target = target.exists();
    let rotate_result = if had_target {
        rotate_backup(target, &backup)
    } else {
        Ok(())
    };
    if let Err(error) = rotate_result {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }

    if let Err(error) = fs::rename(&temp, target) {
        let _ = fs::remove_file(&temp);
        if had_target {
            let _ = fs::rename(&backup, target);
        }
        return Err(error);
    }
    Ok(())
}

fn count_files_with_extension(dir: &Path, extension: &str) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            count += count_files_with_extension(&path, extension);
        } else if file_type.is_file() && has_extension(&path, extension) {
            count += 1;
        }
    }
    count
}

/// Validate that `dir` looks like a complete Terraria 1.4.6.2 `Content/` tree.
pub fn validate_content_dir(dir: &Path) -> ContentValidation {
    let images_dir = dir.join("Images");
    let sounds_dir = dir.join("Sounds");
    let mut missing = Vec::new();

    for image in REQUIRED_CONTENT_IMAGES {
        if !images_dir.join(image).is_file() {
            missing.push(format!("Images/{image}"));
        }
    }

    let sound_count = count_files_with_extension(&sounds_dir, "xnb");
    if sound_count == 0 {
        missing.push("Sounds/*.xnb".to_string());
    }
    if !dir.join("Wave Bank.xwb").is_file() {
        missing.push("Wave Bank.xwb".to_string());
    }

    let image_count = count_files_with_extension(&images_dir, "xnb");
    ContentValidation {
        valid: missing.is_empty(),
        missing,
        image_count,
        sound_count,
    }
}

fn looks_like_content_dir(path: &Path) -> bool {
    path.join("Images").is_dir()
        || path.join("Sounds").is_dir()
        || path.join("Wave Bank.xwb").is_file()
}

fn resolve_content_candidate(path: &Path, allow_unvalidated: bool) -> Option<PathBuf> {
    if !path.is_dir() {
        return None;
    }
    if looks_like_content_dir(path) {
        return Some(path.to_path_buf());
    }
    let nested = path.join("Content");
    if nested.is_dir() {
        return Some(nested);
    }
    if allow_unvalidated {
        Some(path.to_path_buf())
    } else {
        None
    }
}

fn standard_content_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(android_files) = env_path("ANDROID_EXTERNAL_FILES_DIR") {
        candidates.push(android_files.join("Content"));
        candidates.push(android_files.join("terraria-rust").join("Content"));
        candidates.push(android_files);
    }
    if let Some(app_home) = env_path("TERRARIA_RUST_HOME") {
        candidates.push(app_home.join("Content"));
    }
    if let Some(xdg) = env_path("XDG_DATA_HOME") {
        candidates.push(xdg.join("terraria-rust").join("Content"));
        candidates.push(xdg.join("Steam").join("steamapps/common/Terraria/Content"));
    }
    if let Some(home) = env_path("HOME") {
        candidates.push(home.join(".local/share/terraria-rust/Content"));
        candidates.push(home.join(".local/share/Steam/steamapps/common/Terraria/Content"));
        candidates.push(home.join(".steam/steam/steamapps/common/Terraria/Content"));
        candidates.push(home.join(".steam/debian-installation/steamapps/common/Terraria/Content"));
        candidates.push(
            home.join("snap/steam/common/.local/share/Steam/steamapps/common/Terraria/Content"),
        );
        candidates.push(home.join(
            ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/Terraria/Content",
        ));
    }
    if let Some(external) = env_path("EXTERNAL_STORAGE") {
        candidates.push(external.join("Content"));
    }

    candidates
}

/// Find a candidate Terraria `Content/` directory.
///
/// Checks an explicit selection, `TERRARIA_CONTENT_DIR`, then standard
/// Linux/Steam/Android app-storage locations. Explicit and environment paths
/// are returned even when incomplete so onboarding can display validation
/// details; discovered standard paths must at least look like content trees.
pub fn discover_content_dir(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit
        && let Some(found) = resolve_content_candidate(path, true)
    {
        return Some(found);
    }
    if let Some(env_content) = env_path("TERRARIA_CONTENT_DIR")
        && let Some(found) = resolve_content_candidate(&env_content, true)
    {
        return Some(found);
    }
    for candidate in standard_content_candidates() {
        if let Some(found) = resolve_content_candidate(&candidate, false) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    use tr_core::TILE_COUNT;
    use tr_format::Metadata;
    use tr_format::player::Stats;
    use tr_format::world::{Bestiary, Footer, Npcs, SECTIONS, TileRun, WorldHeader};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = env::temp_dir().join(format!(
                "tr-save-manager-{label}-{}-{nanos}-{sequence}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn test_player(name: &str, max_life: i32, max_mana: i32, difficulty: u8) -> PlayerFile {
        PlayerFile {
            name: name.to_string(),
            difficulty,
            stats: Stats {
                max_life,
                max_mana,
                ..Stats::default()
            },
            ..PlayerFile::default()
        }
    }

    fn test_world(
        name: &str,
        width: i32,
        height: i32,
        seed: &str,
        is_crimson: bool,
        game_mode: i32,
        hardmode: bool,
    ) -> World {
        let header = WorldHeader {
            name: name.to_string(),
            seed: seed.to_string(),
            id: 7,
            width,
            height,
            game_mode,
            crimson: is_crimson,
            hardmode,
            ..WorldHeader::default()
        };
        let columns = (0..width as usize)
            .map(|_| {
                vec![TileRun {
                    repeats: (height - 1) as u16,
                    ..TileRun::default()
                }]
            })
            .collect();
        World {
            metadata: Metadata::default(),
            offsets: [0; SECTIONS.len()],
            frame_important: [false; TILE_COUNT],
            frame_padding: 0,
            header: header.clone(),
            columns,
            chests: Vec::new(),
            signs: Vec::new(),
            npcs: Npcs::default(),
            entities: Vec::new(),
            plates: Vec::new(),
            rooms: Vec::new(),
            bestiary: Bestiary::default(),
            powers: Vec::new(),
            footer: Footer {
                valid: true,
                name: header.name,
                id: header.id,
            },
        }
    }

    #[test]
    fn profile_paths_and_ensure_dirs() {
        let temp = TempDir::new("paths");
        let paths = ProfilePaths::from_root(&temp.path);
        assert_eq!(paths.root, temp.path);
        assert_eq!(paths.players_dir, temp.path.join("Players"));
        assert_eq!(paths.worlds_dir, temp.path.join("Worlds"));
        assert_eq!(paths.mods_dir, temp.path.join("Mods"));
        assert_eq!(SaveManager::new(&temp.path).mods_dir(), paths.mods_dir);
        paths.ensure_dirs().unwrap();
        assert!(paths.mods_dir.is_dir());
        assert!(paths.players_dir.is_dir());
        assert!(paths.worlds_dir.is_dir());
        assert!(paths.list_players().unwrap().is_empty());
        assert!(paths.list_worlds().unwrap().is_empty());
    }

    #[test]
    fn player_atomic_save_rotation_list_and_load() {
        let temp = TempDir::new("player");
        let paths = ProfilePaths::from_root(&temp.path);
        let first = test_player("Alice", 400, 200, 1);

        let saved = paths.save_player_atomic(&first, "Alice").unwrap();
        assert_eq!(saved, paths.players_dir.join("Alice.plr"));
        assert!(!paths.players_dir.join("Alice.plr.tmp").exists());
        assert!(!paths.players_dir.join("Alice.plr.bak").exists());
        assert_eq!(ProfilePaths::load_player(&saved).unwrap(), first);

        let second = test_player("Alice", 500, 300, 2);
        paths.save_player_atomic(&second, "Alice").unwrap();
        let backup = paths.players_dir.join("Alice.plr.bak");
        assert!(backup.is_file());
        assert!(!paths.players_dir.join("Alice.plr.tmp").exists());
        assert_eq!(ProfilePaths::load_player(&saved).unwrap(), second);
        assert_eq!(ProfilePaths::load_player(&backup).unwrap(), first);

        fs::write(paths.players_dir.join("Corrupt.plr"), b"not encrypted").unwrap();
        let bob = test_player("Bob", 100, 20, 0);
        paths.save_player_atomic(&bob, "Bob").unwrap();

        let listed = paths.list_players().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "Alice");
        assert_eq!(listed[0].max_life, 500);
        assert_eq!(listed[0].max_mana, 300);
        assert_eq!(listed[0].difficulty, 2);
        assert_eq!(listed[1].name, "Bob");
        assert_eq!(listed[1].path, paths.players_dir.join("Bob.plr"));
    }

    #[test]
    fn sanitize_filename_stem_blocks_traversal_and_invalid_chars() {
        assert_eq!(sanitize_filename_stem(""), "unnamed");
        assert_eq!(sanitize_filename_stem(".."), "unnamed");
        assert_eq!(sanitize_filename_stem("  .  "), "unnamed");
        let cleaned = sanitize_filename_stem("../my:player?*<>|\\name");
        assert!(!cleaned.is_empty());
        assert!(!cleaned.contains(['/', '\\', ':', '?', '*', '<', '>', '|']));
        assert!(!cleaned.starts_with('.'));

        let long = sanitize_filename_stem(&"a".repeat(120));
        assert_eq!(long.chars().count(), 80);
    }

    #[test]
    fn player_save_uses_sanitized_stem_inside_players_dir() {
        let temp = TempDir::new("player-sanitize");
        let paths = ProfilePaths::from_root(&temp.path);
        let player = test_player("Hero", 100, 20, 0);
        let saved = paths
            .save_player_atomic(&player, "../escape/hero?")
            .unwrap();
        assert_eq!(saved.parent(), Some(paths.players_dir.as_path()));
        assert!(saved.is_file());
        assert!(!temp.path.join("escape").exists());
        assert_eq!(paths.list_players().unwrap().len(), 1);
    }

    #[test]
    fn world_atomic_save_rotation_list_and_load() {
        let temp = TempDir::new("world");
        let paths = ProfilePaths::from_root(&temp.path);
        let first = test_world("Surface", 2, 3, "12345", false, 0, false);
        let first_bytes = first.encode().unwrap();

        let saved = paths.save_world_atomic(&first, "Surface").unwrap();
        assert_eq!(saved, paths.worlds_dir.join("Surface.wld"));
        assert!(!paths.worlds_dir.join("Surface.wld.tmp").exists());
        assert!(!paths.worlds_dir.join("Surface.wld.bak").exists());
        assert_eq!(
            ProfilePaths::load_world(&saved).unwrap(),
            World::decode(&first_bytes).unwrap()
        );

        let second = test_world("Surface", 4, 5, "67890", true, 3, true);
        paths.save_world_atomic(&second, "Surface").unwrap();
        let backup = paths.worlds_dir.join("Surface.wld.bak");
        assert!(backup.is_file());
        assert!(!paths.worlds_dir.join("Surface.wld.tmp").exists());

        let loaded_backup = ProfilePaths::load_world(&backup).unwrap();
        assert_eq!(loaded_backup.header.name, "Surface");
        assert_eq!(loaded_backup.header.width, 2);
        assert_eq!(loaded_backup.header.height, 3);
        assert_eq!(loaded_backup.header.seed, "12345");
        assert!(!loaded_backup.header.crimson);
        assert_eq!(loaded_backup.header.game_mode, 0);
        assert!(!loaded_backup.header.hardmode);

        fs::write(paths.worlds_dir.join("Corrupt.wld"), b"broken world").unwrap();
        let other = test_world("Crimson", 1, 1, "seed", true, 2, true);
        paths.save_world_atomic(&other, "Crimson").unwrap();

        let listed = paths.list_worlds().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "Crimson");
        assert_eq!(listed[0].width, 1);
        assert_eq!(listed[0].height, 1);
        assert_eq!(listed[0].seed, "seed");
        assert!(listed[0].is_crimson);
        assert_eq!(listed[0].game_mode, 2);
        assert!(listed[0].hardmode);
        assert_eq!(listed[1].name, "Surface");
        assert_eq!(listed[1].width, 4);
        assert_eq!(listed[1].height, 5);
        assert_eq!(listed[1].seed, "67890");
        assert!(listed[1].is_crimson);
        assert_eq!(listed[1].game_mode, 3);
        assert!(listed[1].hardmode);
    }

    #[test]
    fn world_save_uses_sanitized_stem_inside_worlds_dir() {
        let temp = TempDir::new("world-sanitize");
        let paths = ProfilePaths::from_root(&temp.path);
        let world = test_world("Test", 1, 1, "seed", false, 0, false);
        let saved = paths.save_world_atomic(&world, "../../bad/world").unwrap();
        assert_eq!(saved.parent(), Some(paths.worlds_dir.as_path()));
        assert!(saved.is_file());
        assert!(!temp.path.join("bad").exists());
    }

    #[test]
    fn validate_content_dir_reports_missing_and_complete() {
        let temp = TempDir::new("content");
        let missing = validate_content_dir(&temp.path);
        assert!(!missing.valid);
        assert_eq!(missing.image_count, 0);
        assert_eq!(missing.sound_count, 0);
        assert!(missing.missing.contains(&"Images/Tiles_0.xnb".to_string()));
        assert!(missing.missing.contains(&"Images/Wall_1.xnb".to_string()));
        assert!(
            missing
                .missing
                .contains(&"Images/Inventory_Back.xnb".to_string())
        );
        assert!(missing.missing.contains(&"Sounds/*.xnb".to_string()));
        assert!(missing.missing.contains(&"Wave Bank.xwb".to_string()));

        let images = temp.path.join("Images");
        let sounds = temp.path.join("Sounds");
        fs::create_dir_all(&images).unwrap();
        fs::create_dir_all(&sounds).unwrap();
        fs::write(images.join("Tiles_0.xnb"), b"a").unwrap();
        fs::write(sounds.join("Sound_0.xnb"), b"b").unwrap();

        let incomplete = validate_content_dir(&temp.path);
        assert!(!incomplete.valid);
        assert_eq!(incomplete.image_count, 1);
        assert_eq!(incomplete.sound_count, 1);
        assert!(
            incomplete
                .missing
                .contains(&"Images/Wall_1.xnb".to_string())
        );
        assert!(
            incomplete
                .missing
                .contains(&"Images/Inventory_Back.xnb".to_string())
        );
        assert!(incomplete.missing.contains(&"Wave Bank.xwb".to_string()));
        assert!(
            !incomplete
                .missing
                .contains(&"Images/Tiles_0.xnb".to_string())
        );

        fs::write(images.join("Wall_1.xnb"), b"a").unwrap();
        fs::write(images.join("Inventory_Back.xnb"), b"a").unwrap();
        fs::write(images.join("Extra.XNB"), b"a").unwrap();
        fs::write(sounds.join("Sound_1.xnb"), b"b").unwrap();
        fs::write(temp.path.join("Wave Bank.xwb"), b"c").unwrap();

        let complete = validate_content_dir(&temp.path);
        assert!(complete.valid);
        assert!(complete.missing.is_empty());
        assert_eq!(complete.image_count, 4);
        assert_eq!(complete.sound_count, 2);
    }

    #[test]
    fn discover_content_dir_accepts_explicit_and_nested_content() {
        let temp = TempDir::new("discover");
        let content = temp.path.join("Content");
        fs::create_dir_all(content.join("Images")).unwrap();
        fs::write(content.join("Images/Tiles_0.xnb"), b"x").unwrap();

        let found = discover_content_dir(Some(&content)).unwrap();
        assert_eq!(found, content);

        let from_parent = discover_content_dir(Some(&temp.path)).unwrap();
        assert_eq!(from_parent, content);

        let paths = ProfilePaths::from_root(&temp.path);
        assert_eq!(paths.content_dir, Some(content));
    }

    #[test]
    fn discover_content_dir_returns_incomplete_explicit_path_for_onboarding() {
        let temp = TempDir::new("discover-incomplete");
        let found = discover_content_dir(Some(&temp.path));
        assert_eq!(found, Some(temp.path.clone()));
        let report = validate_content_dir(&found.unwrap());
        assert!(!report.valid);
    }

    #[test]
    fn create_character_and_list_summaries_round_trip() {
        let temp = TempDir::new("create-character");
        let manager = SaveManager::from_root(&temp.path);
        let form = CharacterCreateState {
            name: "Alice".into(),
            difficulty: Difficulty::Hardcore,
            hair_style: 42,
            clothing_style: 5,
            hair_color: Color::rgb(1, 2, 3),
            eye_color: Color::rgb(4, 5, 6),
            skin_color: Color::rgb(7, 8, 9),
            undershirt_color: Color::rgb(10, 11, 12),
            shirt_color: Color::rgb(13, 14, 15),
            pants_color: Color::rgb(16, 17, 18),
            shoe_color: Color::rgb(19, 20, 21),
            ..CharacterCreateState::default()
        };

        let path = manager.create_character(&form).unwrap();
        assert_eq!(path, manager.paths.players_dir.join("Alice.plr"));
        assert!(path.is_file());

        let loaded = SaveManager::load_player(&path).unwrap();
        assert_eq!(loaded.name, "Alice");
        assert_eq!(loaded.difficulty, Difficulty::Hardcore.as_index());
        assert_eq!(loaded.appearance.hair_style, 42);
        assert_eq!(loaded.appearance.skin_variant, 5);
        assert_eq!(loaded.stats.life, 100);
        assert_eq!(loaded.stats.max_life, 100);
        assert_eq!(loaded.stats.mana, 20);
        assert_eq!(loaded.stats.max_mana, 20);
        assert_eq!(loaded.colors.hair, [1, 2, 3]);
        assert_eq!(loaded.colors.eyes, [4, 5, 6]);
        assert_eq!(loaded.colors.skin, [7, 8, 9]);
        assert_eq!(loaded.colors.undershirt, [10, 11, 12]);
        assert_eq!(loaded.colors.shirt, [13, 14, 15]);
        assert_eq!(loaded.colors.pants, [16, 17, 18]);
        assert_eq!(loaded.colors.shoes, [19, 20, 21]);
        assert_eq!(loaded.inventory[0].item_id, 3507);
        assert_eq!(loaded.inventory[1].item_id, 3509);
        assert_eq!(loaded.inventory[2].item_id, 3506);
        assert_eq!(loaded.inventory[3].item_id, 0);

        let summaries = manager.list_character_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        let summary = &summaries[0];
        assert_eq!(summary.name, "Alice");
        assert_eq!(summary.difficulty, Difficulty::Hardcore);
        assert_eq!(summary.max_life, 100);
        assert_eq!(summary.max_mana, 20);
        assert!(!summary.favorite);
        assert!(!summary.cloud);
        assert_eq!(summary.path_hint, path.to_string_lossy());
    }

    #[test]
    fn create_journey_character_has_journey_starter_items() {
        let temp = TempDir::new("journey-character");
        let manager = SaveManager::from_root(&temp.path);
        let form = CharacterCreateState {
            name: "Traveller".into(),
            difficulty: Difficulty::Journey,
            ..CharacterCreateState::default()
        };
        let path = manager.create_character(&form).unwrap();
        let loaded = SaveManager::load_player(&path).unwrap();
        assert_eq!(loaded.difficulty, Difficulty::Journey.as_index());
        assert_eq!(loaded.inventory[0].item_id, 3507);
        assert_eq!(loaded.inventory[1].item_id, 3509);
        assert_eq!(loaded.inventory[2].item_id, 3506);
        let items = &loaded.inventory[..6];
        assert!(
            items
                .iter()
                .any(|item| item.item_id == ITEM_FLEDGLING_WINGS)
        );
        assert!(items.iter().any(|item| item.item_id == 50));
        assert!(
            items
                .iter()
                .any(|item| item.item_id == 8 && item.stack == 20)
        );

        let summaries = manager.list_character_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].difficulty, Difficulty::Journey);
    }

    #[test]
    fn create_character_rejects_invalid_form() {
        let temp = TempDir::new("invalid-character");
        let manager = SaveManager::from_root(&temp.path);
        let blank = CharacterCreateState {
            name: "   ".into(),
            ..CharacterCreateState::default()
        };
        assert!(manager.create_character(&blank).is_err());
        let bad_style = CharacterCreateState {
            name: "Bad".into(),
            hair_style: 166,
            ..CharacterCreateState::default()
        };
        assert!(manager.create_character(&bad_style).is_err());
        assert!(manager.list_character_summaries().unwrap().is_empty());
    }

    #[test]
    fn create_world_sized_and_list_summaries_round_trip() {
        let temp = TempDir::new("create-world");
        let manager = SaveManager::from_root(&temp.path);
        let form = WorldCreateState {
            name: "Crimson Test".into(),
            size_idx: 0,
            difficulty: Difficulty::Expert,
            evil_mode: 2,
            seed: "67890".into(),
        };
        let mut progress = Vec::new();
        let path = manager
            .create_world_sized(&form, 240, 120, |value, label| {
                progress.push((value, label.to_owned()));
            })
            .unwrap();
        assert_eq!(path, manager.paths.worlds_dir.join("Crimson Test.wld"));
        assert!(path.is_file());

        let labels: Vec<&str> = progress.iter().map(|(_, label)| label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Generating terrain...",
                "Carving caverns...",
                "Growing trees...",
                "Placing chests...",
                "Settling liquids...",
                "Saving world...",
            ]
        );
        assert!(progress.windows(2).all(|window| window[0].0 < window[1].0));
        assert_eq!(progress.last().unwrap().0, 1.0);

        let loaded = SaveManager::load_world(&path).unwrap();
        assert_eq!(loaded.header.name, "Crimson Test");
        assert_eq!(loaded.header.seed, "67890");
        assert_eq!(loaded.header.width, 240);
        assert_eq!(loaded.header.height, 120);
        assert!(loaded.header.crimson);
        assert_eq!(
            loaded.header.game_mode,
            i32::from(Difficulty::Expert.as_index())
        );
        assert!(!loaded.header.hardmode);
        assert_eq!(loaded.footer.name, "Crimson Test");
        assert_eq!(loaded.footer.id, loaded.header.id);
        assert_eq!(loaded.columns.len(), 240);
        assert!(loaded.columns.iter().all(|column| {
            column
                .iter()
                .map(|run| u32::from(run.repeats) + 1)
                .sum::<u32>()
                == 120
        }));

        let summaries = manager.list_world_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        let summary = &summaries[0];
        assert_eq!(summary.name, "Crimson Test");
        assert_eq!(summary.seed, "67890");
        assert_eq!(summary.width, 240);
        assert_eq!(summary.height, 120);
        assert_eq!(summary.size, MenuWorldSize::Small);
        assert!(summary.evil_is_crimson);
        assert_eq!(summary.difficulty, Difficulty::Expert);
        assert!(!summary.hardmode);
        assert!(!summary.favorite);
        assert_eq!(summary.path_hint, path.to_string_lossy());
    }

    #[test]
    fn create_world_random_evil_matches_ui_summary_resolution() {
        let temp = TempDir::new("random-evil-world");
        let manager = SaveManager::from_root(&temp.path);
        let form = WorldCreateState {
            name: "Random World".into(),
            size_idx: 0,
            difficulty: Difficulty::Journey,
            evil_mode: 0,
            seed: "random seed".into(),
        };
        let expected =
            tr_ui::menus::resolve_evil_is_crimson(form.evil_mode, &form.seed, &form.name).unwrap();
        let path = manager
            .create_world_sized(&form, 120, 80, |_, _| {})
            .unwrap();
        let loaded = SaveManager::load_world(&path).unwrap();
        assert_eq!(loaded.header.crimson, expected);
        assert_eq!(
            loaded.header.game_mode,
            i32::from(Difficulty::Journey.as_index())
        );

        let summaries = manager.list_world_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].evil_is_crimson, expected);
        assert_eq!(summaries[0].difficulty, Difficulty::Journey);
    }

    #[test]
    fn toggle_favorite_persists_in_summaries_and_clears_sidecar() {
        let temp = TempDir::new("toggle-favorite");
        let manager = SaveManager::from_root(&temp.path);
        let player_form = CharacterCreateState {
            name: "FavChar".into(),
            ..CharacterCreateState::default()
        };
        let player_path = manager.create_character(&player_form).unwrap();
        assert!(!manager.list_character_summaries().unwrap()[0].favorite);
        assert!(manager.toggle_favorite(&player_path).unwrap());
        assert!(favorite_sidecar(&player_path).is_file());
        assert!(manager.list_character_summaries().unwrap()[0].favorite);
        assert!(!manager.toggle_favorite(&player_path).unwrap());
        assert!(!favorite_sidecar(&player_path).exists());
        assert!(!manager.list_character_summaries().unwrap()[0].favorite);

        let world_form = WorldCreateState {
            name: "FavWorld".into(),
            size_idx: 0,
            difficulty: Difficulty::Classic,
            evil_mode: 1,
            seed: "1".into(),
        };
        let world_path = manager
            .create_world_sized(&world_form, 80, 60, |_, _| {})
            .unwrap();
        assert!(!manager.list_world_summaries().unwrap()[0].favorite);
        assert!(manager.toggle_favorite(&world_path).unwrap());
        assert!(manager.list_world_summaries().unwrap()[0].favorite);
        assert!(!manager.toggle_favorite(&world_path).unwrap());
        assert!(!manager.list_world_summaries().unwrap()[0].favorite);
    }

    #[test]
    fn rename_player_updates_internal_name_file_and_favorite() {
        let temp = TempDir::new("rename-player");
        let manager = SaveManager::from_root(&temp.path);
        let form = CharacterCreateState {
            name: "Old Hero".into(),
            ..CharacterCreateState::default()
        };
        let old_path = manager.create_character(&form).unwrap();
        assert!(manager.toggle_favorite(&old_path).unwrap());
        fs::write(path_with_suffix(&old_path, ".bak"), b"old backup").unwrap();

        let new_path = manager.rename_player(&old_path, "New Hero").unwrap();
        assert_eq!(new_path, manager.paths.players_dir.join("New Hero.plr"));
        assert!(new_path.is_file());
        assert!(!old_path.exists());
        assert!(!path_with_suffix(&old_path, ".bak").exists());
        assert!(!favorite_sidecar(&old_path).exists());
        assert!(favorite_sidecar(&new_path).is_file());

        let loaded = SaveManager::load_player(&new_path).unwrap();
        assert_eq!(loaded.name, "New Hero");
        let summaries = manager.list_character_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "New Hero");
        assert!(summaries[0].favorite);
        assert_eq!(summaries[0].path_hint, new_path.to_string_lossy());
    }

    #[test]
    fn rename_world_updates_header_footer_file_and_favorite() {
        let temp = TempDir::new("rename-world");
        let manager = SaveManager::from_root(&temp.path);
        let form = WorldCreateState {
            name: "Old World".into(),
            size_idx: 0,
            difficulty: Difficulty::Classic,
            evil_mode: 2,
            seed: "seed-1".into(),
        };
        let old_path = manager
            .create_world_sized(&form, 100, 70, |_, _| {})
            .unwrap();
        assert!(manager.toggle_favorite(&old_path).unwrap());
        fs::write(path_with_suffix(&old_path, ".bak"), b"old backup").unwrap();

        let new_path = manager.rename_world(&old_path, "New World").unwrap();
        assert_eq!(new_path, manager.paths.worlds_dir.join("New World.wld"));
        assert!(new_path.is_file());
        assert!(!old_path.exists());
        assert!(!path_with_suffix(&old_path, ".bak").exists());
        assert!(!favorite_sidecar(&old_path).exists());
        assert!(favorite_sidecar(&new_path).is_file());

        let loaded = SaveManager::load_world(&new_path).unwrap();
        assert_eq!(loaded.header.name, "New World");
        assert_eq!(loaded.footer.name, "New World");
        assert_eq!(loaded.header.seed, "seed-1");
        let summaries = manager.list_world_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "New World");
        assert_eq!(summaries[0].seed, "seed-1");
        assert!(summaries[0].evil_is_crimson);
        assert!(summaries[0].favorite);
        assert_eq!(summaries[0].path_hint, new_path.to_string_lossy());
    }

    #[test]
    fn delete_player_cleans_save_backup_and_favorite() {
        let temp = TempDir::new("delete-player");
        let manager = SaveManager::from_root(&temp.path);
        let form = CharacterCreateState {
            name: "Delete Me".into(),
            ..CharacterCreateState::default()
        };
        let path = manager.create_character(&form).unwrap();
        assert!(manager.toggle_favorite(&path).unwrap());
        fs::write(path_with_suffix(&path, ".bak"), b"backup").unwrap();
        fs::write(path_with_suffix(&path, ".tmp"), b"temp").unwrap();

        manager.delete_player(&path).unwrap();
        assert!(!path.exists());
        assert!(!path_with_suffix(&path, ".bak").exists());
        assert!(!path_with_suffix(&path, ".tmp").exists());
        assert!(!favorite_sidecar(&path).exists());
        assert!(manager.list_character_summaries().unwrap().is_empty());
    }

    #[test]
    fn delete_world_cleans_save_backup_and_favorite() {
        let temp = TempDir::new("delete-world");
        let manager = SaveManager::from_root(&temp.path);
        let form = WorldCreateState {
            name: "Delete World".into(),
            size_idx: 0,
            difficulty: Difficulty::Classic,
            evil_mode: 0,
            seed: "3".into(),
        };
        let path = manager
            .create_world_sized(&form, 80, 60, |_, _| {})
            .unwrap();
        assert!(manager.toggle_favorite(&path).unwrap());
        fs::write(path_with_suffix(&path, ".bak"), b"backup").unwrap();
        fs::write(path_with_suffix(&path, ".tmp"), b"temp").unwrap();

        manager.delete_world(&path).unwrap();
        assert!(!path.exists());
        assert!(!path_with_suffix(&path, ".bak").exists());
        assert!(!path_with_suffix(&path, ".tmp").exists());
        assert!(!favorite_sidecar(&path).exists());
        assert!(manager.list_world_summaries().unwrap().is_empty());
    }
}
