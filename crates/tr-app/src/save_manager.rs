//! Cross-platform Desktop and Android save manager for player/world profiles,
//! atomic writes with `.bak` rotation, and `Content/` discovery/validation.
//!
//! All filesystem work lives here; codecs stay in `tr-format`. Paths are
//! resolved from environment variables only, with no hard-coded machine paths.

#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tr_format::player::PlayerFile;
use tr_format::world::World;

const REQUIRED_CONTENT_IMAGES: [&str; 3] = ["Tiles_0.xnb", "Wall_1.xnb", "Inventory_Back.xnb"];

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
    pub content_dir: Option<PathBuf>,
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
        Self {
            root,
            players_dir,
            worlds_dir,
            content_dir,
        }
    }

    /// Resolve the platform default save root.
    ///
    /// Precedence: `TERRARIA_RUST_HOME`, Android's
    /// `ANDROID_EXTERNAL_FILES_DIR`, Linux `XDG_DATA_HOME`, Linux `HOME`,
    /// then the current directory as a last resort.
    pub fn default_platform() -> Self {
        let root = if let Some(root) = env_path("TERRARIA_RUST_HOME") {
            root
        } else if let Some(android_files) = env_path("ANDROID_EXTERNAL_FILES_DIR") {
            android_files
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

    /// Create `Players/` and `Worlds/` if they do not already exist.
    pub fn ensure_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(&self.players_dir)?;
        fs::create_dir_all(&self.worlds_dir)?;
        Ok(())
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
        paths.ensure_dirs().unwrap();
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
}
