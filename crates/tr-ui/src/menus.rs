//! Vanilla-style title, character, world, multiplayer, and in-game panel state
//! machines for Terraria 1.4.6.2.
//!
//! All interaction here is presentation-only and deterministic: menu
//! navigation emits typed [`MenuAction`] values, inventory/chest/crafting
//! panels mutate local slot state, and NPC shop transactions validate against
//! an explicit copper balance. The application routes emitted actions to the
//! simulation or shell.
#![forbid(unsafe_code)]

use tr_core::{Color, ItemId, NpcId};

use crate::inventory::{DEFAULT_MAX_STACK, ItemStack};
use crate::settings::SettingsTab;

/// Number of hotbar slots at the front of the player inventory (`0..10`).
pub const HOTBAR_SLOTS: usize = 10;
/// Default maximum stack size for slot operations.
pub const MAX_STACK: u32 = DEFAULT_MAX_STACK;
/// Default number of crafting recipes visible at once.
pub const DEFAULT_VISIBLE_RECIPES: usize = 10;
/// Maximum trimmed character name length.
pub const CHARACTER_NAME_MAX: usize = 20;
/// Maximum trimmed world name length.
pub const WORLD_NAME_MAX: usize = 30;
/// Maximum world seed length.
pub const WORLD_SEED_MAX: usize = 64;

/// Copper value of one silver coin.
pub const COPPER_PER_SILVER: u64 = 100;
/// Copper value of one gold coin.
pub const COPPER_PER_GOLD: u64 = 10_000;
/// Copper value of one platinum coin.
pub const COPPER_PER_PLATINUM: u64 = 1_000_000;

/// Top-level application/menu screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppScreen {
    /// Title menu.
    #[default]
    Title,
    /// Full navigation, entered via MenuController::with_content_available.
    MainMenu,
    CharacterSelect,
    CharacterCreate,
    WorldGenProgress,
    MultiplayerMenu,
    Achievements,
    Workshop,
    Credits,
    ContentOnboarding,
    /// Saved character selection.
    PlayerSelect,
    /// Character creation form.
    PlayerCreate,
    /// Saved world selection.
    WorldSelect,
    /// World creation form.
    WorldCreate,
    /// Multiplayer connection configuration.
    MultiplayerConnect,
    /// Settings screen.
    Settings,
    /// Active single-player or multiplayer gameplay.
    InGame,
    /// Pause overlay while in gameplay.
    Pause,
}

/// Player/world difficulty selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Difficulty {
    /// Classic.
    #[default]
    Classic,
    /// Expert.
    Expert,
    /// Master.
    Master,
    /// Journey.
    Journey,
    /// Character-only difficulty.
    Mediumcore,
    /// Character-only difficulty.
    Hardcore,
}

impl Difficulty {
    pub const CHARACTER: [Self; 4] = [
        Self::Journey,
        Self::Classic,
        Self::Mediumcore,
        Self::Hardcore,
    ];
    pub const WORLD: [Self; 4] = [Self::Journey, Self::Classic, Self::Expert, Self::Master];

    /// Convert a zero-based difficulty index into a difficulty.
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Classic),
            1 => Some(Self::Expert),
            2 => Some(Self::Master),
            3 => Some(Self::Journey),
            4 => Some(Self::Mediumcore),
            5 => Some(Self::Hardcore),
            _ => None,
        }
    }

    /// Stable indices 0 through 3 for worlds, with 4 and 5 reserved for characters.
    pub const fn as_index(self) -> u8 {
        match self {
            Self::Classic => 0,
            Self::Expert => 1,
            Self::Master => 2,
            Self::Journey => 3,
            Self::Mediumcore => 4,
            Self::Hardcore => 5,
        }
    }
}

/// Summary of a saved player character shown in the character list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterSummary {
    pub favorite: bool,
    pub cloud: bool,
    /// Character display name.
    pub name: String,
    /// Maximum life at the current progression stage.
    pub max_life: u32,
    /// Maximum mana at the current progression stage.
    pub max_mana: u32,
    /// Selected difficulty.
    pub difficulty: Difficulty,
    /// Relative path hint for the local save file.
    pub path_hint: String,
}

impl CharacterSummary {
    /// Construct a fresh character summary with default 100 life and 20 mana.
    pub fn new(name: impl Into<String>, difficulty: Difficulty) -> Self {
        let name = name.into();
        Self {
            favorite: false,
            cloud: false,
            path_hint: format!(".local/players/{name}.plr"),
            name,
            max_life: 100,
            max_mana: 20,
            difficulty,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewAnimation {
    #[default]
    Idle,
    Walk,
    Jump,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterColor {
    Hair,
    Eyes,
    Skin,
    Undershirt,
    Shirt,
    Pants,
    Shoes,
}

impl CharacterColor {
    pub const ALL: [Self; 7] = [
        Self::Hair,
        Self::Eyes,
        Self::Skin,
        Self::Undershirt,
        Self::Shirt,
        Self::Pants,
        Self::Shoes,
    ];
}

/// HSL slider positions in 0..=1. The hue endpoints both represent red.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorPicker {
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
}

fn unit(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

impl ColorPicker {
    pub fn new(hue: f32, saturation: f32, lightness: f32) -> Self {
        Self {
            hue: unit(hue),
            saturation: unit(saturation),
            lightness: unit(lightness),
        }
    }

    pub fn from_rgb(color: Color) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(|v| f32::from(v) / 255.0);
        let high = r.max(g).max(b);
        let low = r.min(g).min(b);
        let lightness = (high + low) * 0.5;
        let chroma = high - low;
        if chroma == 0.0 {
            return Self::new(0.0, 0.0, lightness);
        }
        let sector = if high == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if high == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        Self::new(
            sector / 6.0,
            chroma / (1.0 - (2.0 * lightness - 1.0).abs()),
            lightness,
        )
    }

    pub fn to_rgb(self) -> Color {
        let h = unit(self.hue) * 6.0;
        let l = unit(self.lightness);
        let chroma = (1.0 - (2.0 * l - 1.0).abs()) * unit(self.saturation);
        let x = chroma * (1.0 - (h % 2.0 - 1.0).abs());
        let rgb = match h as u8 {
            1 => [x, chroma, 0.0],
            2 => [0.0, chroma, x],
            3 => [0.0, x, chroma],
            4 => [x, 0.0, chroma],
            5 => [chroma, 0.0, x],
            _ => [chroma, x, 0.0],
        };
        let offset = l - chroma * 0.5;
        let [r, g, b] = rgb.map(|v| ((v + offset) * 255.0).round() as u8);
        Color::rgb(r, g, b)
    }
}

/// Editable character creation form state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterCreateState {
    /// Character name.
    pub name: String,
    /// Difficulty selection.
    pub difficulty: Difficulty,
    pub clothing_style: u8,
    pub male: bool,
    pub preview_animation: PreviewAnimation,
    pub eye_color: Color,
    pub undershirt_color: Color,
    pub shoe_color: Color,
    /// Hair style index.
    pub hair_style: u16,
    /// Skin color.
    pub skin_color: Color,
    /// Hair color.
    pub hair_color: Color,
    /// Shirt color.
    pub shirt_color: Color,
    /// Pants color.
    pub pants_color: Color,
}

impl Default for CharacterCreateState {
    fn default() -> Self {
        Self {
            name: String::new(),
            difficulty: Difficulty::Classic,
            hair_style: 1,
            clothing_style: 0,
            male: true,
            preview_animation: PreviewAnimation::Idle,
            eye_color: Color::rgb(60, 90, 115),
            undershirt_color: Color::WHITE,
            shoe_color: Color::rgb(65, 46, 32),
            skin_color: Color::rgb(255, 210, 170),
            hair_color: Color::rgb(90, 60, 40),
            shirt_color: Color::rgb(80, 140, 200),
            pants_color: Color::rgb(60, 60, 80),
        }
    }
}

impl CharacterCreateState {
    pub fn set_hair_style(&mut self, style: u16) {
        self.hair_style = style.clamp(1, 165);
    }

    pub fn set_clothing_style(&mut self, style: u8) {
        self.clothing_style = style.min(10);
    }

    pub fn toggle_gender(&mut self) {
        self.male = !self.male;
    }

    pub fn cycle_preview(&mut self) {
        self.preview_animation = match self.preview_animation {
            PreviewAnimation::Idle => PreviewAnimation::Walk,
            PreviewAnimation::Walk => PreviewAnimation::Jump,
            PreviewAnimation::Jump => PreviewAnimation::Idle,
        };
    }

    pub fn color_picker(&self, target: CharacterColor) -> ColorPicker {
        ColorPicker::from_rgb(match target {
            CharacterColor::Hair => self.hair_color,
            CharacterColor::Eyes => self.eye_color,
            CharacterColor::Skin => self.skin_color,
            CharacterColor::Undershirt => self.undershirt_color,
            CharacterColor::Shirt => self.shirt_color,
            CharacterColor::Pants => self.pants_color,
            CharacterColor::Shoes => self.shoe_color,
        })
    }

    pub fn set_color(&mut self, target: CharacterColor, picker: ColorPicker) {
        self.set_rgb(target, picker.to_rgb());
    }

    fn set_rgb(&mut self, target: CharacterColor, color: Color) {
        match target {
            CharacterColor::Hair => self.hair_color = color,
            CharacterColor::Eyes => self.eye_color = color,
            CharacterColor::Skin => self.skin_color = color,
            CharacterColor::Undershirt => self.undershirt_color = color,
            CharacterColor::Shirt => self.shirt_color = color,
            CharacterColor::Pants => self.pants_color = color,
            CharacterColor::Shoes => self.shoe_color = color,
        }
    }

    /// Randomize appearance only. The caller supplies the random stream.
    pub fn randomize(&mut self, mut draw: impl FnMut() -> u32) {
        self.hair_style = (draw() % 165 + 1) as u16;
        self.clothing_style = (draw() % 11) as u8;
        self.male = draw() % 2 == 0;
        for target in CharacterColor::ALL {
            let [r, g, b, _] = draw().to_le_bytes();
            self.set_rgb(target, Color::rgb(r, g, b));
        }
    }

    /// Validate this form and report the first problem found.
    pub fn validate(&self) -> Result<(), MenuError> {
        validate_name(&self.name, CHARACTER_NAME_MAX)?;
        if !(1..=165).contains(&self.hair_style) || self.clothing_style > 10 {
            return Err(MenuError::InvalidStyle);
        }
        Ok(())
    }

    /// Validate and convert into a saved character summary.
    pub fn to_summary(&self) -> Result<CharacterSummary, MenuError> {
        self.validate()?;
        Ok(CharacterSummary::new(self.name.trim(), self.difficulty))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WorldSize {
    #[default]
    Small,
    Medium,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WorldEvil {
    #[default]
    Random,
    Corruption,
    Crimson,
}

pub const SECRET_SEEDS: [&str; 8] = [
    "for the worthy",
    "not the bees",
    "05162020",
    "celebrationmk10",
    "the constant",
    "no traps",
    "don't dig up",
    "get fixed boi",
];

/// Summary of a saved world shown in the world list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldSummary {
    pub seed: String,
    pub favorite: bool,
    pub size: WorldSize,
    /// World display name.
    pub name: String,
    /// World width in tiles.
    pub width: u32,
    /// World height in tiles.
    pub height: u32,
    /// Whether the world's evil biome is Crimson (otherwise Corruption).
    pub evil_is_crimson: bool,
    /// World difficulty.
    pub difficulty: Difficulty,
    /// Whether the world has entered Hardmode.
    pub hardmode: bool,
    /// Relative path hint for the local save file.
    pub path_hint: String,
}

/// Editable world creation form state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldCreateState {
    /// World name.
    pub name: String,
    /// Size index: `0` Small, `1` Medium, `2` Large.
    pub size_idx: u8,
    /// World difficulty.
    pub difficulty: Difficulty,
    /// Evil mode: `0` Random, `1` Corruption, `2` Crimson.
    pub evil_mode: u8,
    /// World generation seed.
    pub seed: String,
}

impl Default for WorldCreateState {
    fn default() -> Self {
        Self {
            name: String::new(),
            size_idx: 0,
            difficulty: Difficulty::Classic,
            evil_mode: 0,
            seed: String::new(),
        }
    }
}

impl WorldCreateState {
    pub fn set_size(&mut self, size: WorldSize) {
        self.size_idx = size as u8;
    }

    pub fn size(&self) -> Result<WorldSize, MenuError> {
        match self.size_idx {
            0 => Ok(WorldSize::Small),
            1 => Ok(WorldSize::Medium),
            2 => Ok(WorldSize::Large),
            _ => Err(MenuError::InvalidSize),
        }
    }

    pub fn set_evil(&mut self, evil: WorldEvil) {
        self.evil_mode = evil as u8;
    }

    pub fn select_secret_seed(&mut self, index: usize) -> bool {
        let Some(seed) = SECRET_SEEDS.get(index) else {
            return false;
        };
        self.seed = (*seed).to_owned();
        true
    }

    /// Use a caller-supplied draw to preview a name.
    pub fn randomize_name(&mut self, draw: u32) {
        const ADJECTIVES: [&str; 6] = ["Distant", "Violet", "Quiet", "Silver", "Hidden", "Windy"];
        const PLACES: [&str; 6] = ["Estuary", "Grove", "Marsh", "Plateau", "Vale", "Cove"];
        let draw = draw as usize;
        self.name = format!(
            "{} {}",
            ADJECTIVES[draw % ADJECTIVES.len()],
            PLACES[draw / ADJECTIVES.len() % PLACES.len()]
        );
    }

    /// Validate this form and report the first problem found.
    pub fn validate(&self) -> Result<(), MenuError> {
        validate_name(&self.name, WORLD_NAME_MAX)?;
        self.size()?;
        if !Difficulty::WORLD.contains(&self.difficulty) {
            return Err(MenuError::InvalidDifficulty);
        }
        if self.evil_mode > 2 {
            return Err(MenuError::InvalidEvilMode);
        }
        if self.seed.chars().count() > WORLD_SEED_MAX {
            return Err(MenuError::SeedTooLong);
        }
        if self.seed.chars().any(char::is_control) {
            return Err(MenuError::InvalidName);
        }
        Ok(())
    }

    /// Validate and build the resulting world summary.
    pub fn to_summary(&self) -> Result<WorldSummary, MenuError> {
        self.validate()?;
        let (width, height) = world_dimensions(self.size_idx)?;
        let evil_is_crimson = resolve_evil_is_crimson(self.evil_mode, &self.seed, &self.name)?;
        let name = self.name.trim().to_owned();
        Ok(WorldSummary {
            favorite: false,
            seed: self.seed.clone(),
            size: self.size()?,
            path_hint: format!(".local/worlds/{name}.wld"),
            name,
            width,
            height,
            evil_is_crimson,
            difficulty: self.difficulty,
            hardmode: false,
        })
    }
}

/// Validate a character creation form.
pub fn validate_character_create(state: &CharacterCreateState) -> Result<(), MenuError> {
    state.validate()
}

/// Validate a world creation form.
pub fn validate_world_create(state: &WorldCreateState) -> Result<(), MenuError> {
    state.validate()
}

/// Dimensions in tiles for a world size index.
pub fn world_dimensions(size_idx: u8) -> Result<(u32, u32), MenuError> {
    match size_idx {
        0 => Ok((4200, 1200)),
        1 => Ok((6400, 1800)),
        2 => Ok((8400, 2400)),
        _ => Err(MenuError::InvalidSize),
    }
}

/// Resolve the effective evil biome for a world.
///
/// Random mode deterministically hashes the seed and world name so identical
/// inputs always produce the same result.
pub fn resolve_evil_is_crimson(evil_mode: u8, seed: &str, name: &str) -> Result<bool, MenuError> {
    match evil_mode {
        0 => {
            let mut hash: u32 = 2_166_136_261;
            for byte in seed.bytes().chain(name.trim().bytes()) {
                hash ^= u32::from(byte);
                hash = hash.wrapping_mul(16_777_619);
            }
            Ok(hash & 1 == 1)
        }
        1 => Ok(false),
        2 => Ok(true),
        _ => Err(MenuError::InvalidEvilMode),
    }
}

/// Fractions are private so that even a malformed update cannot store NaN.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldGenProgress {
    progress: f32,
    pub step_label: String,
    sub_progress: f32,
    pub world_name: String,
    pub seed: String,
}

// Both floats are always finite.
impl Eq for WorldGenProgress {}

impl WorldGenProgress {
    pub fn update(&mut self, progress: f32, step_label: impl Into<String>, sub_progress: f32) {
        self.progress = unit(progress);
        self.step_label = step_label.into();
        self.sub_progress = unit(sub_progress);
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }
    pub fn sub_progress(&self) -> f32 {
        self.sub_progress
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiplayerMode {
    JoinViaIp,
    HostAndPlay,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkshopTab {
    #[default]
    ResourcePacks,
    ModPacks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopPack {
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkshopState {
    pub tab: WorkshopTab,
    pub resource_packs: Vec<WorkshopPack>,
    pub mod_packs: Vec<WorkshopPack>,
}

impl WorkshopState {
    pub fn packs(&self) -> &[WorkshopPack] {
        match self.tab {
            WorkshopTab::ResourcePacks => &self.resource_packs,
            WorkshopTab::ModPacks => &self.mod_packs,
        }
    }

    fn packs_mut(&mut self) -> &mut Vec<WorkshopPack> {
        match self.tab {
            WorkshopTab::ResourcePacks => &mut self.resource_packs,
            WorkshopTab::ModPacks => &mut self.mod_packs,
        }
    }

    pub fn toggle(&mut self, index: usize) -> Option<bool> {
        let pack = self.packs_mut().get_mut(index)?;
        pack.enabled = !pack.enabled;
        Some(pack.enabled)
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        let packs = self.packs_mut();
        if from >= packs.len() || to >= packs.len() {
            return false;
        }
        let pack = packs.remove(from);
        packs.insert(to, pack);
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentOnboarding {
    pub selected_path: Option<std::path::PathBuf>,
}

impl ContentOnboarding {
    pub const INSTRUCTIONS: &str = "Select the Content folder from your local installation, then confirm to prepare it for this device.";
}

/// Multiplayer connect form state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiplayerConnectState {
    /// Server host name or IP address.
    pub host: String,
    pub max_players: u8,
    /// Server port.
    pub port: u16,
    /// Optional server password.
    pub password: String,
    /// Last status or error message displayed to the player.
    pub status_message: String,
}

impl Default for MultiplayerConnectState {
    fn default() -> Self {
        Self {
            max_players: 8,
            host: "127.0.0.1".to_owned(),
            port: 7777,
            password: String::new(),
            status_message: String::new(),
        }
    }
}

impl MultiplayerConnectState {
    /// Validate host and port before connecting.
    pub fn validate(&self) -> Result<(), MenuError> {
        let host = self.host.trim();
        if host.is_empty()
            || host.chars().count() > 253
            || host.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(MenuError::InvalidHost);
        }
        if self.port == 0 {
            return Err(MenuError::InvalidPort);
        }
        Ok(())
    }

    /// Validate and build the multiplayer connect action.
    pub fn connect_action(&self) -> Result<MenuAction, MenuError> {
        self.validate()?;
        Ok(MenuAction::ConnectMultiplayer {
            host: self.host.trim().to_owned(),
            port: self.port,
            password: self.password.clone(),
        })
    }
}

/// Keep the original path hint stable when changing a display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTarget {
    Character(String),
    World(String),
}

/// Typed intent emitted by menu navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Start single-player gameplay with the selected character/world names.
    StartSingleplayer {
        /// Selected character name.
        player: String,
        /// Selected world name.
        world: String,
    },
    /// Persist a newly created character.
    CreatePlayer(CharacterCreateState),
    /// Persist a newly created world.
    CreateWorld(WorldCreateState),
    /// Connect to a multiplayer server.
    ConnectMultiplayer {
        /// Server host.
        host: String,
        /// Server port.
        port: u16,
        /// Server password.
        password: String,
    },
    HostAndPlay {
        player: String,
        world: String,
        port: u16,
        password: String,
        max_players: u8,
    },
    PrepareContent(std::path::PathBuf),
    CopySeed(String),
    SetFavorite {
        save: SaveTarget,
        favorite: bool,
    },
    SetCloud {
        path_hint: String,
        cloud: bool,
    },
    Rename {
        save: SaveTarget,
        name: String,
    },
    Delete(SaveTarget),
    /// Resume gameplay from the pause overlay.
    ResumeGame,
    /// Save and return to the title screen.
    SaveAndExit,
    /// Quit the application.
    QuitApp,
}

/// Keyboard/gamepad menu navigation input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuInput {
    /// Move selection up.
    Up,
    /// Move selection down.
    Down,
    /// Activate the current selection.
    Confirm,
    /// Go back to the previous screen.
    Back,
}

/// Menu validation failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuError {
    InvalidStyle,
    InvalidDifficulty,
    InvalidMaxPlayers,
    MissingContentPath,
    /// Required name was blank.
    EmptyName,
    /// Name exceeded its maximum length.
    NameTooLong,
    /// Name contained a control character.
    InvalidName,
    /// World size index was not `0..=2`.
    InvalidSize,
    /// World evil mode was not `0..=2`.
    InvalidEvilMode,
    /// World seed exceeded its maximum length.
    SeedTooLong,
    /// Multiplayer host was blank or malformed.
    InvalidHost,
    /// Multiplayer port was zero.
    InvalidPort,
    MissingWorld,
    /// No character was selected when starting a world.
    MissingCharacter,
}

impl std::fmt::Display for MenuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidStyle => "invalid hair or clothing style",
            Self::InvalidDifficulty => "invalid difficulty for this form",
            Self::InvalidMaxPlayers => "maximum players must be positive",
            Self::MissingContentPath => "select a Content folder",
            Self::EmptyName => "name cannot be empty",
            Self::NameTooLong => "name is too long",
            Self::InvalidName => "name contains invalid characters",
            Self::InvalidSize => "invalid world size",
            Self::InvalidEvilMode => "invalid world evil mode",
            Self::SeedTooLong => "world seed is too long",
            Self::InvalidHost => "invalid server host",
            Self::InvalidPort => "invalid server port",
            Self::MissingWorld => "select a world first",
            Self::MissingCharacter => "select a character first",
        };
        f.write_str(message)
    }
}

impl std::error::Error for MenuError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainMenuOption {
    SinglePlayer,
    Multiplayer,
    Achievements,
    Workshop,
    Settings,
    Credits,
    Exit,
}

impl MainMenuOption {
    pub const ALL: [Self; 7] = [
        Self::SinglePlayer,
        Self::Multiplayer,
        Self::Achievements,
        Self::Workshop,
        Self::Settings,
        Self::Credits,
        Self::Exit,
    ];
}

/// Title/character/world/multiplayer/pause navigation state machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuController {
    /// Title for legacy navigation or MainMenu for the expanded flow.
    pub home: AppScreen,
    pub settings_tab: SettingsTab,
    pub workshop: WorkshopState,
    pub onboarding: ContentOnboarding,
    pub credits_offset: u32,
    pub world_gen: WorldGenProgress,
    pub multiplayer_mode: Option<MultiplayerMode>,
    pub pending_delete: Option<SaveTarget>,
    /// Currently active screen.
    pub screen: AppScreen,
    /// Selected option index on the current screen.
    pub selection: usize,
    /// Saved characters available for selection.
    pub characters: Vec<CharacterSummary>,
    /// Saved worlds available for selection.
    pub worlds: Vec<WorldSummary>,
    /// Character creation form state.
    pub character_create: CharacterCreateState,
    /// World creation form state.
    pub world_create: WorldCreateState,
    /// Multiplayer connection form state.
    pub multiplayer: MultiplayerConnectState,
    /// Index of the currently selected character, if any.
    pub selected_character: Option<usize>,
    /// Index of the currently selected world, if any.
    pub selected_world: Option<usize>,
    /// Screen to return to when leaving Settings.
    pub settings_return: AppScreen,
    /// Most recent validation error, cleared on the next navigation input.
    pub last_error: Option<String>,
}

impl MenuController {
    /// Create a controller on the title screen with empty save lists.
    pub fn new() -> Self {
        Self::default()
    }

    /// The shell checks content availability at startup and after preparation.
    pub fn with_content_available(available: bool) -> Self {
        let mut controller = Self::new();
        controller.set_content_available(available);
        controller
    }

    pub fn set_content_available(&mut self, available: bool) {
        self.home = AppScreen::MainMenu;
        self.multiplayer_mode = None;
        self.go(if available {
            AppScreen::MainMenu
        } else {
            AppScreen::ContentOnboarding
        });
    }

    fn go(&mut self, screen: AppScreen) {
        self.screen = screen;
        self.selection = 0;
        self.pending_delete = None;
        self.last_error = None;
    }

    fn character_list(&self) -> AppScreen {
        if self.home == AppScreen::Title {
            AppScreen::PlayerSelect
        } else {
            AppScreen::CharacterSelect
        }
    }

    /// List rows are followed by New. In the expanded flow Back is also a row.
    pub fn option_count(&self) -> usize {
        if self.pending_delete.is_some() {
            return 1;
        }
        match self.screen {
            AppScreen::Title => 4,
            AppScreen::MainMenu => MainMenuOption::ALL.len(),
            AppScreen::PlayerSelect => self.characters.len() + 1,
            AppScreen::CharacterSelect => self.characters.len() + 2,
            AppScreen::WorldSelect => {
                self.worlds.len() + 1 + usize::from(self.home == AppScreen::MainMenu)
            }
            AppScreen::CharacterCreate => 2,
            AppScreen::WorldCreate if self.home == AppScreen::MainMenu => 2,
            AppScreen::MultiplayerConnect if self.multiplayer_mode.is_some() => 2,
            AppScreen::MultiplayerMenu | AppScreen::MultiplayerConnect => 3,
            AppScreen::Settings => SettingsTab::ALL.len(),
            AppScreen::Workshop => self.workshop.packs().len() + 2,
            AppScreen::WorldGenProgress => 0,
            AppScreen::Pause => 2,
            _ => 1,
        }
    }

    pub fn advance_credits(&mut self, pixels: u32) {
        if self.screen == AppScreen::Credits {
            self.credits_offset = self.credits_offset.saturating_add(pixels);
        }
    }

    fn selected_save(&self) -> Option<SaveTarget> {
        match self.screen {
            AppScreen::PlayerSelect | AppScreen::CharacterSelect => Some(SaveTarget::Character(
                self.characters.get(self.selection)?.path_hint.clone(),
            )),
            AppScreen::WorldSelect => Some(SaveTarget::World(
                self.worlds.get(self.selection)?.path_hint.clone(),
            )),
            _ => None,
        }
    }

    pub fn toggle_favorite(&mut self) -> Option<MenuAction> {
        if self.pending_delete.is_some() {
            return None;
        }
        let save = self.selected_save()?;
        let flag = match save {
            SaveTarget::Character(_) => &mut self.characters[self.selection].favorite,
            SaveTarget::World(_) => &mut self.worlds[self.selection].favorite,
        };
        *flag = !*flag;
        Some(MenuAction::SetFavorite {
            save,
            favorite: *flag,
        })
    }

    pub fn toggle_cloud(&mut self) -> Option<MenuAction> {
        if self.pending_delete.is_some() {
            return None;
        }
        let SaveTarget::Character(path_hint) = self.selected_save()? else {
            return None;
        };
        let character = &mut self.characters[self.selection];
        character.cloud = !character.cloud;
        Some(MenuAction::SetCloud {
            path_hint,
            cloud: character.cloud,
        })
    }

    pub fn copy_seed(&self) -> Option<MenuAction> {
        if self.screen != AppScreen::WorldSelect || self.pending_delete.is_some() {
            return None;
        }
        Some(MenuAction::CopySeed(
            self.worlds.get(self.selection)?.seed.clone(),
        ))
    }

    pub fn rename_selected(&mut self, name: &str) -> Option<MenuAction> {
        if self.pending_delete.is_some() {
            return None;
        }
        let save = self.selected_save()?;
        let (field, limit) = match save {
            SaveTarget::Character(_) => (
                &mut self.characters[self.selection].name,
                CHARACTER_NAME_MAX,
            ),
            SaveTarget::World(_) => (&mut self.worlds[self.selection].name, WORLD_NAME_MAX),
        };
        if let Err(error) = validate_name(name, limit) {
            self.last_error = Some(error.to_string());
            return None;
        }
        self.last_error = None;
        *field = name.trim().to_owned();
        Some(MenuAction::Rename {
            save,
            name: field.clone(),
        })
    }

    /// Confirm accepts the prompt, Back cancels. Recheck identity after a list refresh.
    pub fn request_delete(&mut self) -> bool {
        if self.pending_delete.is_none() {
            self.pending_delete = self.selected_save();
        }
        self.pending_delete.is_some()
    }

    pub fn confirm_delete(&mut self) -> Option<MenuAction> {
        let save = self.pending_delete.take()?;
        if self.selected_save()? != save {
            return None;
        }
        let selected = match save {
            SaveTarget::Character(_) => {
                self.characters.remove(self.selection);
                &mut self.selected_character
            }
            SaveTarget::World(_) => {
                self.worlds.remove(self.selection);
                &mut self.selected_world
            }
        };
        *selected = match *selected {
            Some(i) if i == self.selection => None,
            Some(i) if i > self.selection => Some(i - 1),
            other => other,
        };
        Some(MenuAction::Delete(save))
    }

    /// Accept the shell's actual generated world, or return to the editable form.
    pub fn finish_generation(&mut self, result: Result<WorldSummary, String>) {
        if self.screen != AppScreen::WorldGenProgress {
            return;
        }
        match result {
            Ok(summary) => self.add_world(summary),
            Err(error) => {
                self.go(AppScreen::WorldCreate);
                self.last_error = Some(error);
            }
        }
    }

    fn add_world(&mut self, summary: WorldSummary) {
        self.go(AppScreen::WorldSelect);
        self.selection = self.worlds.len();
        self.selected_world = Some(self.selection);
        self.worlds.push(summary);
    }

    pub fn finish_connection(&mut self, result: Result<(), String>) {
        if self.screen != AppScreen::MultiplayerConnect {
            return;
        }
        match result {
            Ok(()) => {
                self.multiplayer.status_message.clear();
                self.multiplayer.password.clear();
                self.go(AppScreen::InGame);
            }
            Err(error) => self.multiplayer.status_message = error,
        }
    }

    /// Route one navigation input, returning any emitted action.
    pub fn handle_input(&mut self, input: MenuInput) -> Option<MenuAction> {
        match input {
            MenuInput::Up => {
                self.handle_up();
                None
            }
            MenuInput::Down => {
                self.handle_down();
                None
            }
            MenuInput::Confirm => self.handle_confirm(),
            MenuInput::Back => self.handle_back(),
        }
    }

    /// Move selection up with wrap-around.
    pub fn handle_up(&mut self) -> Option<MenuAction> {
        self.move_selection(-1);
        None
    }

    /// Move selection down with wrap-around.
    pub fn handle_down(&mut self) -> Option<MenuAction> {
        self.move_selection(1);
        None
    }

    /// Activate the current selection.
    pub fn handle_confirm(&mut self) -> Option<MenuAction> {
        self.last_error = None;
        if self.pending_delete.is_some() {
            return self.confirm_delete();
        }
        match self.confirm() {
            Ok(action) => action,
            Err(error) => {
                self.last_error = Some(error.to_string());
                None
            }
        }
    }

    fn confirm(&mut self) -> Result<Option<MenuAction>, MenuError> {
        use AppScreen::*;
        match self.screen {
            Title => {
                self.home = Title;
                self.multiplayer_mode = None;
                match self.selection {
                    0 => self.go(PlayerSelect),
                    1 => self.go(MultiplayerConnect),
                    2 => self.open_settings(),
                    _ => {
                        self.selection = 0;
                        return Ok(Some(MenuAction::QuitApp));
                    }
                }
            }
            MainMenu => {
                self.home = MainMenu;
                self.multiplayer_mode = None;
                match MainMenuOption::ALL.get(self.selection) {
                    Some(MainMenuOption::SinglePlayer) => self.go(CharacterSelect),
                    Some(MainMenuOption::Multiplayer) => self.go(MultiplayerMenu),
                    Some(MainMenuOption::Achievements) => self.go(Achievements),
                    Some(MainMenuOption::Workshop) => self.go(Workshop),
                    Some(MainMenuOption::Settings) => self.open_settings(),
                    Some(MainMenuOption::Credits) => {
                        self.credits_offset = 0;
                        self.go(Credits);
                    }
                    Some(MainMenuOption::Exit) => return Ok(Some(MenuAction::QuitApp)),
                    None => {}
                }
            }
            ContentOnboarding => {
                let path = self
                    .onboarding
                    .selected_path
                    .as_ref()
                    .filter(|path| !path.as_os_str().is_empty())
                    .ok_or(MenuError::MissingContentPath)?;
                return Ok(Some(MenuAction::PrepareContent(path.clone())));
            }
            PlayerSelect | CharacterSelect => {
                if self.selection < self.characters.len() {
                    self.selected_character = Some(self.selection);
                    self.go(
                        if self.multiplayer_mode == Some(MultiplayerMode::JoinViaIp) {
                            MultiplayerConnect
                        } else {
                            WorldSelect
                        },
                    );
                } else if self.selection == self.characters.len() {
                    self.character_create = CharacterCreateState::default();
                    self.go(if self.screen == PlayerSelect {
                        PlayerCreate
                    } else {
                        CharacterCreate
                    });
                } else {
                    self.handle_back();
                }
            }
            PlayerCreate | CharacterCreate => {
                if self.selection == 1 {
                    return Ok(self.handle_back());
                }
                if self.screen == CharacterCreate
                    && !Difficulty::CHARACTER.contains(&self.character_create.difficulty)
                {
                    return Err(MenuError::InvalidDifficulty);
                }
                let summary = self.character_create.to_summary()?;
                self.go(self.character_list());
                self.selection = self.characters.len();
                self.selected_character = Some(self.selection);
                self.characters.push(summary);
                return Ok(Some(MenuAction::CreatePlayer(
                    self.character_create.clone(),
                )));
            }
            WorldSelect => {
                if self.selection < self.worlds.len() {
                    let player = self.player_name()?;
                    let world = self.worlds[self.selection].name.clone();
                    self.selected_world = Some(self.selection);
                    if self.multiplayer_mode == Some(MultiplayerMode::HostAndPlay) {
                        self.go(MultiplayerConnect);
                    } else {
                        self.go(InGame);
                        return Ok(Some(MenuAction::StartSingleplayer { player, world }));
                    }
                } else if self.selection == self.worlds.len() {
                    self.world_create = WorldCreateState::default();
                    self.go(WorldCreate);
                } else {
                    self.handle_back();
                }
            }
            WorldCreate => {
                if self.selection == 1 {
                    return Ok(self.handle_back());
                }
                if self.home == Title {
                    self.add_world(self.world_create.to_summary()?);
                } else {
                    self.world_create.validate()?;
                    self.world_gen = crate::menus::WorldGenProgress {
                        world_name: self.world_create.name.trim().to_owned(),
                        seed: self.world_create.seed.clone(),
                        ..Default::default()
                    };
                    self.go(WorldGenProgress);
                }
                return Ok(Some(MenuAction::CreateWorld(self.world_create.clone())));
            }
            MultiplayerMenu => {
                self.multiplayer_mode = Some(match self.selection {
                    0 => MultiplayerMode::JoinViaIp,
                    1 => MultiplayerMode::HostAndPlay,
                    _ => return Ok(self.handle_back()),
                });
                self.multiplayer.status_message.clear();
                self.multiplayer.password.clear();
                self.go(CharacterSelect);
            }
            MultiplayerConnect if self.multiplayer_mode.is_some() && self.selection == 1 => {
                return Ok(self.handle_back());
            }
            MultiplayerConnect => return self.connect().map(Some),
            Settings => {
                if let Some(tab) = SettingsTab::ALL.get(self.selection) {
                    self.settings_tab = *tab;
                }
            }
            Workshop => match self.selection {
                0 => self.workshop.tab = WorkshopTab::ResourcePacks,
                1 => self.workshop.tab = WorkshopTab::ModPacks,
                row => {
                    self.workshop.toggle(row - 2);
                }
            },
            Achievements | Credits => return Ok(self.handle_back()),
            WorldGenProgress | InGame => {}
            Pause => {
                if self.selection == 0 {
                    self.go(InGame);
                    return Ok(Some(MenuAction::ResumeGame));
                }
                self.multiplayer_mode = None;
                self.go(self.home);
                return Ok(Some(MenuAction::SaveAndExit));
            }
        }
        Ok(None)
    }

    fn player_name(&self) -> Result<String, MenuError> {
        self.selected_character
            .and_then(|i| self.characters.get(i))
            .map(|player| player.name.clone())
            .ok_or(MenuError::MissingCharacter)
    }

    fn connect(&mut self) -> Result<MenuAction, MenuError> {
        if self.multiplayer_mode == Some(MultiplayerMode::HostAndPlay) {
            let player = self.player_name()?;
            let world = self
                .selected_world
                .and_then(|i| self.worlds.get(i))
                .ok_or(MenuError::MissingWorld)?;
            if self.multiplayer.port == 0 {
                return Err(MenuError::InvalidPort);
            }
            if self.multiplayer.max_players == 0 {
                return Err(MenuError::InvalidMaxPlayers);
            }
            self.multiplayer.status_message = format!("Hosting {}...", world.name);
            Ok(MenuAction::HostAndPlay {
                player,
                world: world.name.clone(),
                port: self.multiplayer.port,
                password: self.multiplayer.password.clone(),
                max_players: self.multiplayer.max_players,
            })
        } else {
            let action = self.multiplayer.connect_action()?;
            self.multiplayer.status_message = format!(
                "Connecting to {}:{}...",
                self.multiplayer.host.trim(),
                self.multiplayer.port
            );
            Ok(action)
        }
    }

    /// Navigate back one screen. Generation and content preparation require
    /// an explicit result from the shell before navigation can continue.
    pub fn handle_back(&mut self) -> Option<MenuAction> {
        use AppScreen::*;
        self.last_error = None;
        if self.pending_delete.take().is_some() {
            return None;
        }
        let target = match self.screen {
            MainMenu | Title | WorldGenProgress => return None,
            ContentOnboarding => return Some(MenuAction::QuitApp),
            PlayerSelect => Title,
            CharacterSelect => {
                if self.multiplayer_mode.take().is_some() {
                    MultiplayerMenu
                } else {
                    MainMenu
                }
            }
            PlayerCreate => PlayerSelect,
            CharacterCreate => CharacterSelect,
            WorldSelect => {
                self.go(self.character_list());
                self.selection = self
                    .selected_character
                    .unwrap_or(0)
                    .min(self.characters.len());
                return None;
            }
            WorldCreate => WorldSelect,
            MultiplayerMenu | Achievements | Workshop | Credits => MainMenu,
            MultiplayerConnect => match self.multiplayer_mode {
                Some(MultiplayerMode::JoinViaIp) => CharacterSelect,
                Some(MultiplayerMode::HostAndPlay) => WorldSelect,
                None => Title,
            },
            Settings => self.settings_return,
            InGame => Pause,
            Pause => InGame,
        };
        self.go(target);
        None
    }

    /// Open Settings and remember the caller, including the pause menu.
    pub fn open_settings(&mut self) {
        if self.screen != AppScreen::Settings {
            self.settings_return = self.screen;
            self.go(AppScreen::Settings);
            self.selection = self.settings_tab as usize;
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.pending_delete.is_some() {
            return;
        }
        self.last_error = None;
        let count = self.option_count();
        if count == 0 {
            self.selection = 0;
            return;
        }
        let current = self.selection.min(count - 1);
        self.selection = if delta < 0 {
            if current == 0 { count - 1 } else { current - 1 }
        } else if current + 1 >= count {
            0
        } else {
            current + 1
        };
        if self.screen == AppScreen::Settings {
            self.settings_tab = SettingsTab::ALL[self.selection];
        }
    }
}

fn validate_name(name: &str, max_len: usize) -> Result<(), MenuError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(MenuError::EmptyName);
    }
    if trimmed.chars().count() > max_len {
        return Err(MenuError::NameTooLong);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(MenuError::InvalidName);
    }
    Ok(())
}

/// Stack held on the mouse/touch cursor while a container is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CursorStack {
    /// Stack on the cursor, if any.
    pub item: Option<ItemStack>,
}

impl CursorStack {
    /// Construct a cursor holding a stack.
    pub fn with_item(item: ItemStack) -> Self {
        Self {
            item: item.normalized(),
        }
    }

    /// Whether the cursor is empty.
    pub fn is_empty(&self) -> bool {
        self.item.is_none()
    }
}

/// Maximum stack size for an item.
pub const fn max_stack_for_item(_item: ItemId) -> u32 {
    MAX_STACK
}

/// Left-click a slot: pick up, place, merge same items up to max stack, or swap.
pub fn left_click_slot(cursor: &mut CursorStack, slot: &mut Option<ItemStack>) {
    let cur = cursor.item.and_then(ItemStack::normalized);
    let slot_stack = slot.and_then(ItemStack::normalized);
    match (cur, slot_stack) {
        (None, None) => {
            cursor.item = None;
            *slot = None;
        }
        (None, Some(s)) => {
            cursor.item = Some(s);
            *slot = None;
        }
        (Some(c), None) => {
            *slot = Some(c);
            cursor.item = None;
        }
        (Some(c), Some(s)) if c.item == s.item => {
            let max = max_stack_for_item(s.item);
            let space = max.saturating_sub(s.stack);
            let moved = c.stack.min(space);
            *slot = Some(ItemStack::new(s.item, s.stack + moved));
            let remaining = c.stack - moved;
            cursor.item = if remaining == 0 {
                None
            } else {
                Some(ItemStack::new(c.item, remaining))
            };
        }
        (Some(c), Some(s)) => {
            cursor.item = Some(s);
            *slot = Some(c);
        }
    }
}

/// Right-click a slot: split a stack in half (or take one), or place one item.
pub fn right_click_slot(cursor: &mut CursorStack, slot: &mut Option<ItemStack>) {
    let cur = cursor.item.and_then(ItemStack::normalized);
    let slot_stack = slot.and_then(ItemStack::normalized);
    match (cur, slot_stack) {
        (None, None) => {
            cursor.item = None;
            *slot = None;
        }
        (None, Some(s)) => {
            if s.stack <= 1 {
                cursor.item = Some(s);
                *slot = None;
            } else {
                let take = s.stack.div_ceil(2);
                let remain = s.stack - take;
                cursor.item = Some(ItemStack::new(s.item, take));
                *slot = Some(ItemStack::new(s.item, remain));
            }
        }
        (Some(c), None) => {
            *slot = Some(ItemStack::new(c.item, 1));
            let remain = c.stack - 1;
            cursor.item = if remain == 0 {
                None
            } else {
                Some(ItemStack::new(c.item, remain))
            };
        }
        (Some(c), Some(s)) if c.item == s.item => {
            let max = max_stack_for_item(s.item);
            if s.stack < max {
                *slot = Some(ItemStack::new(s.item, s.stack + 1));
                let remain = c.stack - 1;
                cursor.item = if remain == 0 {
                    None
                } else {
                    Some(ItemStack::new(c.item, remain))
                };
            } else {
                cursor.item = Some(c);
                *slot = Some(s);
            }
        }
        (Some(c), Some(s)) => {
            cursor.item = Some(c);
            *slot = Some(s);
        }
    }
}

fn merge_stack_into_slots(
    source: &mut Option<ItemStack>,
    destination: &mut [Option<ItemStack>],
    fill_empty: bool,
) -> u32 {
    let Some(source_stack) = *source else {
        return 0;
    };
    let Some(mut stack) = source_stack.normalized() else {
        *source = None;
        return 0;
    };
    let mut moved = 0_u32;

    for dest in destination.iter_mut() {
        if stack.stack == 0 {
            break;
        }
        if let Some(dest_stack) = dest.as_mut() {
            if dest_stack.item == stack.item {
                let space = MAX_STACK.saturating_sub(dest_stack.stack);
                if space > 0 {
                    let count = stack.stack.min(space);
                    dest_stack.stack += count;
                    stack.stack -= count;
                    moved += count;
                }
            }
        }
    }

    if fill_empty && stack.stack > 0 {
        if let Some(empty) = destination.iter_mut().find(|slot| slot.is_none()) {
            *empty = Some(stack);
            moved += stack.stack;
            stack.stack = 0;
        }
    }

    *source = if stack.stack > 0 { Some(stack) } else { None };
    moved
}

/// Stack matching items from player inventory slots (excluding hotbar `0..10`)
/// into existing chest stacks, then into empty chest slots.
///
/// Returns the number of item units moved.
pub fn quick_stack_to_chest(
    player_slots: &mut [Option<ItemStack>],
    chest_slots: &mut [Option<ItemStack>],
) -> u32 {
    let mut moved = 0;
    for slot in player_slots.iter_mut().skip(HOTBAR_SLOTS) {
        moved += merge_stack_into_slots(slot, chest_slots, true);
    }
    moved
}

/// Move all chest items into player inventory (merging and filling empties).
///
/// Returns the number of item units moved.
pub fn loot_all_from_chest(
    chest_slots: &mut [Option<ItemStack>],
    player_slots: &mut [Option<ItemStack>],
) -> u32 {
    let mut moved = 0;
    for slot in chest_slots.iter_mut() {
        moved += merge_stack_into_slots(slot, player_slots, true);
    }
    moved
}

/// Move all player items into the chest (merging and filling empties).
///
/// Returns the number of item units moved.
pub fn deposit_all_to_chest(
    player_slots: &mut [Option<ItemStack>],
    chest_slots: &mut [Option<ItemStack>],
) -> u32 {
    let mut moved = 0;
    for slot in player_slots.iter_mut() {
        moved += merge_stack_into_slots(slot, chest_slots, true);
    }
    moved
}

/// Refill existing non-empty chest stacks from matching player items without
/// occupying empty chest slots.
///
/// Returns the number of item units moved.
pub fn restock_chest_from_player(
    player_slots: &mut [Option<ItemStack>],
    chest_slots: &mut [Option<ItemStack>],
) -> u32 {
    restock_existing_stacks(player_slots, chest_slots)
}

fn restock_existing_stacks(
    source: &mut [Option<ItemStack>],
    destination: &mut [Option<ItemStack>],
) -> u32 {
    source
        .iter_mut()
        .map(|slot| merge_stack_into_slots(slot, destination, false))
        .sum()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EquipmentTab {
    #[default]
    Armor,
    Equipment,
    Housing,
    Camera,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentPanelState {
    pub tab: EquipmentTab,
    pub loadout_index: usize,
    pub accessory_visible: [bool; 7],
    pub defense: i32,
    pub housing_query_mode: bool,
    pub selected_npc_banner: Option<u16>,
}

impl Default for EquipmentPanelState {
    fn default() -> Self {
        Self {
            tab: EquipmentTab::Armor,
            loadout_index: 0,
            accessory_visible: [true; 7],
            defense: 0,
            housing_query_mode: false,
            selected_npc_banner: None,
        }
    }
}

impl EquipmentPanelState {
    pub const LOADOUT_COUNT: usize = 3;

    pub fn select_loadout(&mut self, index: usize) -> bool {
        if index >= Self::LOADOUT_COUNT {
            return false;
        }
        self.loadout_index = index;
        true
    }

    pub fn toggle_accessory(&mut self, index: usize) -> Option<bool> {
        let visible = self.accessory_visible.get_mut(index)?;
        *visible = !*visible;
        Some(*visible)
    }

    pub fn select_tab(&mut self, tab: EquipmentTab) {
        self.tab = tab;
        self.housing_query_mode = false;
        self.selected_npc_banner = None;
    }

    /// The query tool and NPC banners are mutually exclusive.
    pub fn select_housing_tool(&mut self, banner: Option<u16>) {
        self.tab = EquipmentTab::Housing;
        self.housing_query_mode = banner.is_none();
        self.selected_npc_banner = banner;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReforgePanelState {
    pub open: bool,
    /// Item ID and current prefix, supplied by the simulation.
    pub item_slot: Option<(u16, u8)>,
    pub cost_copper: u64,
    pub last_prefix_name: String,
}

impl ReforgePanelState {
    pub fn set_item(&mut self, item: Option<(u16, u8)>, cost_copper: u64) {
        self.item_slot = item;
        self.cost_copper = if item.is_some() { cost_copper } else { 0 };
        self.last_prefix_name.clear();
    }

    pub fn can_reforge(&self, copper: u64) -> bool {
        self.open && self.item_slot.is_some() && copper >= self.cost_copper
    }

    /// Present a completed roll and the next quote without changing player funds.
    pub fn show_result(&mut self, prefix: u8, name: impl Into<String>, next_cost: u64) -> bool {
        let Some((_, current)) = &mut self.item_slot else {
            return false;
        };
        if !self.open {
            return false;
        }
        *current = prefix;
        self.last_prefix_name = name.into();
        self.cost_copper = next_cost;
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideCraftingPanelState {
    pub open: bool,
    pub sample_item: Option<u16>,
    pub matching_recipe_indices: Vec<usize>,
    pub scroll: usize,
}

impl GuideCraftingPanelState {
    pub fn set_sample(&mut self, sample: Option<u16>, recipes: &[CraftRecipe]) {
        self.sample_item = sample;
        self.scroll = 0;
        self.matching_recipe_indices.clear();
        if let Some(id) = sample {
            self.matching_recipe_indices
                .extend(recipes.iter().enumerate().filter_map(|(index, recipe)| {
                    recipe
                        .ingredients
                        .iter()
                        .any(|(item, _)| item.get() == id)
                        .then_some(index)
                }));
        }
    }

    pub fn scroll_by(&mut self, rows: isize, visible: usize) {
        let max_scroll = self
            .matching_recipe_indices
            .len()
            .saturating_sub(visible.max(1));
        self.scroll = self.scroll.saturating_add_signed(rows).min(max_scroll);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatLine {
    pub text: String,
    pub color: Color,
    pub ttl_ticks: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatBoxState {
    pub open: bool,
    pub input: String,
    pub messages: Vec<ChatLine>,
    pub max_visible: usize,
}

impl Default for ChatBoxState {
    fn default() -> Self {
        Self {
            open: false,
            input: String::new(),
            messages: Vec::new(),
            max_visible: 10,
        }
    }
}

impl ChatBoxState {
    /// Return outgoing text to the shell. Only received messages enter history.
    pub fn submit(&mut self) -> Option<String> {
        if !self.open || self.input.trim().is_empty() {
            return None;
        }
        self.open = false;
        Some(std::mem::take(&mut self.input))
    }

    pub fn push(&mut self, line: ChatLine) {
        const HISTORY_LIMIT: usize = 500;
        self.messages.push(line);
        let excess = self.messages.len().saturating_sub(HISTORY_LIMIT);
        self.messages.drain(..excess);
    }

    pub fn advance(&mut self, ticks: u32) {
        for line in &mut self.messages {
            line.ttl_ticks = line.ttl_ticks.saturating_sub(ticks);
        }
    }

    /// Chronological order. Opening chat reveals expired lines in the history.
    pub fn visible_lines(&self) -> Vec<&ChatLine> {
        let mut lines: Vec<_> = self
            .messages
            .iter()
            .rev()
            .filter(|line| self.open || line.ttl_ticks > 0)
            .take(self.max_visible)
            .collect();
        lines.reverse();
        lines
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeathOverlayState {
    pub active: bool,
    pub message: String,
    pub coins_dropped_copper: u64,
    pub respawn_seconds: u8,
}

impl DeathOverlayState {
    pub fn show(
        &mut self,
        message: impl Into<String>,
        coins_dropped_copper: u64,
        respawn_seconds: u8,
    ) {
        *self = Self {
            active: true,
            message: message.into(),
            coins_dropped_copper,
            respawn_seconds,
        };
    }

    /// Reaching zero does not imply the simulation has respawned the player.
    pub fn advance(&mut self, seconds: u8) {
        if self.active {
            self.respawn_seconds = self.respawn_seconds.saturating_sub(seconds);
        }
    }

    pub fn dismiss(&mut self) {
        *self = Self::default();
    }
}

/// Chest panel state with editable name, cursor stack, and container actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChestPanelState {
    pub rename_mode: bool,
    pub vault_kind: Option<&'static str>,
    /// Index of the open chest, if any.
    pub open_chest: Option<usize>,
    /// Editable chest name.
    pub name: String,
    /// Stack currently held on the cursor.
    pub cursor: CursorStack,
    /// Slots belonging to the open chest.
    pub chest_slots: Vec<Option<ItemStack>>,
    /// Slots belonging to the player inventory.
    pub player_slots: Vec<Option<ItemStack>>,
    /// Whether the restock control is enabled.
    pub restock_enabled: bool,
}

impl ChestPanelState {
    /// Open a chest by index with an initial name.
    pub fn open(&mut self, chest_index: usize, name: impl Into<String>) {
        self.rename_mode = false;
        self.vault_kind = None;
        self.open_chest = Some(chest_index);
        self.name = name.into();
        self.cursor = CursorStack::default();
        self.restock_enabled = false;
    }

    pub fn open_vault(&mut self, kind: &'static str) {
        self.close();
        self.vault_kind = Some(kind);
        self.name = kind.to_owned();
        self.restock_enabled = false;
    }

    pub fn begin_rename(&mut self) -> bool {
        self.rename_mode = self.open_chest.is_some() && self.vault_kind.is_none();
        self.rename_mode
    }

    /// Close the chest panel and clear the cursor.
    pub fn close(&mut self) {
        self.rename_mode = false;
        self.vault_kind = None;
        self.open_chest = None;
        self.cursor = CursorStack::default();
    }

    /// Replace the editable chest name.
    pub fn rename(&mut self, name: impl Into<String>) {
        self.rename_mode = false;
        if self.vault_kind.is_none() {
            self.name = name.into();
        }
    }

    /// Refill only existing player stacks, including the hotbar.
    pub fn restock_player(&mut self) -> u32 {
        restock_existing_stacks(&mut self.chest_slots, &mut self.player_slots)
    }

    /// Group by item ID, larger stacks first, with all empty slots at the end.
    pub fn sort(&mut self) {
        self.chest_slots.sort_by_key(|slot| match slot {
            Some(stack) => (false, stack.item.get(), std::cmp::Reverse(stack.stack)),
            None => (true, 0, std::cmp::Reverse(0)),
        });
    }

    /// Loot all chest items into the player inventory.
    pub fn loot_all(&mut self) -> u32 {
        loot_all_from_chest(&mut self.chest_slots, &mut self.player_slots)
    }

    /// Deposit all player items into the chest.
    pub fn deposit_all(&mut self) -> u32 {
        deposit_all_to_chest(&mut self.player_slots, &mut self.chest_slots)
    }

    /// Quick-stack matching non-hotbar items into this chest.
    pub fn quick_stack(&mut self) -> u32 {
        quick_stack_to_chest(&mut self.player_slots, &mut self.chest_slots)
    }

    /// Toggle the restock control and return its new state.
    pub fn toggle_restock(&mut self) -> bool {
        self.restock_enabled = !self.restock_enabled;
        self.restock_enabled
    }

    /// Refill existing chest stacks from the player inventory.
    pub fn restock(&mut self) -> u32 {
        restock_chest_from_player(&mut self.player_slots, &mut self.chest_slots)
    }
}

/// Crafting category filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CraftingCategory {
    /// Show all recipes.
    #[default]
    All,
    /// Tools and utility items.
    Tools,
    /// Weapons.
    Weapons,
    /// Armor and accessories.
    Armor,
    /// Building blocks and walls.
    Blocks,
    /// Potions and consumables.
    Potions,
    /// Furniture and stations.
    Furniture,
}

impl CraftingCategory {
    /// All categories in display order.
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Tools,
        Self::Weapons,
        Self::Armor,
        Self::Blocks,
        Self::Potions,
        Self::Furniture,
    ];

    /// Whether a recipe in `recipe_category` passes this filter.
    pub const fn accepts(self, recipe_category: Self) -> bool {
        matches!(
            (self, recipe_category),
            (Self::All, _)
                | (Self::Tools, Self::Tools)
                | (Self::Weapons, Self::Weapons)
                | (Self::Armor, Self::Armor)
                | (Self::Blocks, Self::Blocks)
                | (Self::Potions, Self::Potions)
                | (Self::Furniture, Self::Furniture)
        )
    }
}

/// One crafting recipe entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftRecipe {
    /// Output stack produced by the recipe.
    pub result: ItemStack,
    /// Category used for filtering.
    pub category: CraftingCategory,
    /// Required ingredient items and counts.
    pub ingredients: Vec<(ItemId, u32)>,
}

impl CraftRecipe {
    /// Construct a recipe entry.
    pub fn new(
        result_item: ItemId,
        result_count: u32,
        category: CraftingCategory,
        ingredients: Vec<(ItemId, u32)>,
    ) -> Self {
        Self {
            result: ItemStack::new(result_item, result_count),
            category,
            ingredients,
        }
    }
}

/// Scrollable crafting panel state with category filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftingPanelState {
    /// All known recipes in display order.
    pub recipes: Vec<CraftRecipe>,
    /// Active category filter.
    pub category: CraftingCategory,
    /// Selected index within the filtered recipe list.
    pub selected: usize,
    /// First visible filtered recipe index.
    pub scroll_offset: usize,
    /// Number of recipe rows visible at once.
    pub visible_rows: usize,
}

impl Default for CraftingPanelState {
    fn default() -> Self {
        Self {
            recipes: Vec::new(),
            category: CraftingCategory::All,
            selected: 0,
            scroll_offset: 0,
            visible_rows: DEFAULT_VISIBLE_RECIPES,
        }
    }
}

impl CraftingPanelState {
    /// Construct a panel with recipes and default visibility.
    pub fn new(recipes: Vec<CraftRecipe>) -> Self {
        Self {
            recipes,
            ..Self::default()
        }
    }

    /// Indices of recipes passing the active category filter.
    pub fn filtered_indices(&self) -> Vec<usize> {
        self.recipes
            .iter()
            .enumerate()
            .filter_map(|(index, recipe)| self.category.accepts(recipe.category).then_some(index))
            .collect()
    }

    /// Number of recipes passing the active filter.
    pub fn filtered_len(&self) -> usize {
        self.recipes
            .iter()
            .filter(|recipe| self.category.accepts(recipe.category))
            .count()
    }

    /// Change the category filter and reset selection/scroll.
    pub fn set_category(&mut self, category: CraftingCategory) {
        self.category = category;
        self.selected = 0;
        self.scroll_offset = 0;
    }

    /// Set the number of visible recipe rows (minimum one).
    pub fn set_visible_rows(&mut self, rows: usize) {
        self.visible_rows = rows.max(1);
        self.ensure_selected_visible();
    }

    /// Move selection to the next filtered recipe, wrapping at the end.
    pub fn select_next(&mut self) {
        let len = self.filtered_len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(len - 1);
        self.selected = if self.selected + 1 >= len {
            0
        } else {
            self.selected + 1
        };
        self.ensure_selected_visible();
    }

    /// Move selection to the previous filtered recipe, wrapping at the start.
    pub fn select_prev(&mut self) {
        let len = self.filtered_len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(len - 1);
        self.selected = if self.selected == 0 {
            len - 1
        } else {
            self.selected - 1
        };
        self.ensure_selected_visible();
    }

    /// Scroll the viewport by a signed number of recipe rows.
    pub fn scroll_by(&mut self, delta: i32) {
        let len = self.filtered_len();
        let rows = self.visible_rows.max(1);
        let max_scroll = len.saturating_sub(rows);
        if delta < 0 {
            self.scroll_offset = self
                .scroll_offset
                .saturating_sub(delta.unsigned_abs() as usize);
        } else {
            self.scroll_offset = self.scroll_offset.saturating_add(delta as usize);
        }
        self.scroll_offset = self.scroll_offset.min(max_scroll);
    }

    /// Recipes currently visible in the scroll viewport.
    pub fn visible_recipes(&self) -> Vec<&CraftRecipe> {
        let indices = self.filtered_indices();
        let rows = self.visible_rows.max(1);
        let start = self.scroll_offset.min(indices.len());
        let end = start.saturating_add(rows).min(indices.len());
        indices[start..end]
            .iter()
            .map(|&index| &self.recipes[index])
            .collect()
    }

    /// Currently selected recipe, if the list is non-empty.
    pub fn selected_recipe(&self) -> Option<&CraftRecipe> {
        let filtered: Vec<usize> = self.filtered_indices();
        filtered
            .get(self.selected)
            .and_then(|&index| self.recipes.get(index))
    }

    /// Return a copy of the selected recipe and keep it scrolled into view.
    pub fn craft_selected(&mut self) -> Option<CraftRecipe> {
        self.ensure_selected_visible();
        self.selected_recipe().cloned()
    }

    fn ensure_selected_visible(&mut self) {
        let len = self.filtered_len();
        if len == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        let rows = self.visible_rows.max(1);
        self.selected = self.selected.min(len - 1);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset.saturating_add(rows) {
            self.scroll_offset = self.selected + 1 - rows;
        }
        let max_scroll = len.saturating_sub(rows);
        self.scroll_offset = self.scroll_offset.min(max_scroll);
    }
}

/// Action buttons available in an NPC dialogue panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NpcActionButton {
    /// Open the NPC's shop.
    Shop,
    /// Request healing (e.g., Nurse).
    Heal,
    /// Request reforging (e.g., Goblin Tinkerer).
    Reforge,
    /// Request crafting services.
    Crafting,
    /// Show happiness / housing info.
    Happiness,
    /// Optional quest button added by the shell for the relevant NPC.
    AnglerQuest,
    /// Close the dialogue panel.
    Close,
}

impl NpcActionButton {
    /// Default action buttons shown in NPC dialogue.
    pub const ALL: [Self; 6] = [
        Self::Shop,
        Self::Heal,
        Self::Reforge,
        Self::Crafting,
        Self::Happiness,
        Self::Close,
    ];
}

/// Coin purse breakdown used for shop pricing and display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoinPurse {
    /// Platinum coins.
    pub platinum: u32,
    /// Gold coins.
    pub gold: u32,
    /// Silver coins.
    pub silver: u32,
    /// Copper coins.
    pub copper: u32,
}

impl CoinPurse {
    /// Total value in copper coins.
    pub fn total_copper(self) -> u64 {
        u64::from(self.platinum) * COPPER_PER_PLATINUM
            + u64::from(self.gold) * COPPER_PER_GOLD
            + u64::from(self.silver) * COPPER_PER_SILVER
            + u64::from(self.copper)
    }

    /// Split a copper amount into canonical coin denominations.
    pub fn from_copper(total: u64) -> Self {
        Self {
            platinum: (total / COPPER_PER_PLATINUM) as u32,
            gold: ((total / COPPER_PER_GOLD) % 100) as u32,
            silver: ((total / COPPER_PER_SILVER) % 100) as u32,
            copper: (total % COPPER_PER_SILVER) as u32,
        }
    }
}

/// One item offered in an NPC shop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopItem {
    /// Item sold.
    pub item: ItemId,
    /// Buy price in copper coins.
    pub buy_price: u64,
    /// Sell price in copper coins.
    pub sell_price: u64,
    /// Remaining stock, or `None` for unlimited stock.
    pub stock: Option<u32>,
}

impl ShopItem {
    /// Create an unlimited-stock shop entry.
    pub fn new(item: ItemId, buy_price: u64, sell_price: u64) -> Self {
        Self {
            item,
            buy_price,
            sell_price,
            stock: None,
        }
    }

    /// Set explicit limited stock.
    pub fn with_stock(mut self, stock: u32) -> Self {
        self.stock = Some(stock);
        self
    }
}

/// NPC shop transaction error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopError {
    /// Shop entry index is invalid.
    InvalidItem,
    /// Quantity must be greater than zero.
    InvalidQuantity,
    /// Player does not have enough copper.
    InsufficientFunds,
    /// Requested quantity exceeds remaining shop stock.
    OutOfStock,
    /// Price or balance arithmetic overflowed.
    PriceOverflow,
}

impl std::fmt::Display for ShopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidItem => "invalid shop item",
            Self::InvalidQuantity => "quantity must be positive",
            Self::InsufficientFunds => "insufficient funds",
            Self::OutOfStock => "item is out of stock",
            Self::PriceOverflow => "coin amount overflow",
        };
        f.write_str(message)
    }
}

impl std::error::Error for ShopError {}

/// NPC dialogue and shop panel state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcDialogPanelState {
    pub happiness_text: Option<String>,
    pub angler_quest_text: Option<String>,
    pub reforge: ReforgePanelState,
    pub guide: GuideCraftingPanelState,
    /// Whether the dialogue panel is open.
    pub active: bool,
    /// Active NPC identifier.
    pub npc_id: NpcId,
    /// Active NPC display name.
    pub npc_name: String,
    /// Current dialogue line.
    pub dialogue: String,
    /// Available action buttons.
    pub buttons: Vec<NpcActionButton>,
    /// Most recently pressed action.
    pub active_action: Option<NpcActionButton>,
    /// Whether the shop list is open.
    pub shop_open: bool,
    /// Items offered by the shop.
    pub shop_items: Vec<ShopItem>,
    /// Selected shop entry index.
    pub selected_shop_item: usize,
    /// Player's available copper coins.
    pub player_copper: u64,
}

impl Default for NpcDialogPanelState {
    fn default() -> Self {
        Self {
            active: false,
            happiness_text: None,
            angler_quest_text: None,
            reforge: ReforgePanelState::default(),
            guide: GuideCraftingPanelState::default(),
            npc_id: NpcId::MIN,
            npc_name: String::new(),
            dialogue: String::new(),
            buttons: NpcActionButton::ALL.to_vec(),
            active_action: None,
            shop_open: false,
            shop_items: Vec::new(),
            selected_shop_item: 0,
            player_copper: 0,
        }
    }
}

impl NpcDialogPanelState {
    /// Open a dialogue panel for an NPC.
    pub fn open(npc_id: NpcId, npc_name: impl Into<String>, dialogue: impl Into<String>) -> Self {
        Self {
            active: true,
            npc_id,
            npc_name: npc_name.into(),
            dialogue: dialogue.into(),
            ..Self::default()
        }
    }

    /// Replace the current dialogue line.
    pub fn set_dialogue(&mut self, dialogue: impl Into<String>) {
        self.dialogue = dialogue.into();
    }

    /// Press an action button. Returns false if the button is unavailable.
    pub fn press_button(&mut self, button: NpcActionButton) -> bool {
        if !self.buttons.contains(&button) {
            return false;
        }
        self.active_action = Some(button);
        self.shop_open = button == NpcActionButton::Shop;
        self.reforge.open = button == NpcActionButton::Reforge;
        self.guide.open = button == NpcActionButton::Crafting;
        match button {
            NpcActionButton::Happiness => {
                if let Some(text) = &self.happiness_text {
                    self.dialogue.clone_from(text);
                }
            }
            NpcActionButton::AnglerQuest => {
                if let Some(text) = &self.angler_quest_text {
                    self.dialogue.clone_from(text);
                }
            }
            NpcActionButton::Close => self.active = false,
            _ => {}
        }
        true
    }

    /// Close the dialogue and shop.
    pub fn close(&mut self) {
        self.active = false;
        self.shop_open = false;
        self.reforge.open = false;
        self.guide.open = false;
        self.active_action = None;
    }

    /// Select the next shop entry, wrapping at the end.
    pub fn select_next_shop(&mut self) {
        if self.shop_items.is_empty() {
            self.selected_shop_item = 0;
        } else {
            self.selected_shop_item = (self.selected_shop_item + 1) % self.shop_items.len();
        }
    }

    /// Select the previous shop entry, wrapping at the start.
    pub fn select_prev_shop(&mut self) {
        if self.shop_items.is_empty() {
            self.selected_shop_item = 0;
        } else {
            let len = self.shop_items.len();
            self.selected_shop_item = (self.selected_shop_item + len - 1) % len;
        }
    }

    /// Buy `quantity` of the shop entry at `index` using copper balance.
    pub fn buy(&mut self, index: usize, quantity: u32) -> Result<u64, ShopError> {
        if quantity == 0 {
            return Err(ShopError::InvalidQuantity);
        }
        let Some(entry) = self.shop_items.get_mut(index) else {
            return Err(ShopError::InvalidItem);
        };
        if let Some(stock) = entry.stock {
            if quantity > stock {
                return Err(ShopError::OutOfStock);
            }
        }
        let cost = entry
            .buy_price
            .checked_mul(u64::from(quantity))
            .ok_or(ShopError::PriceOverflow)?;
        if cost > self.player_copper {
            return Err(ShopError::InsufficientFunds);
        }
        self.player_copper -= cost;
        if let Some(stock) = entry.stock.as_mut() {
            *stock -= quantity;
        }
        Ok(cost)
    }

    /// Buy `quantity` of the currently selected shop entry.
    pub fn buy_selected(&mut self, quantity: u32) -> Result<u64, ShopError> {
        self.buy(self.selected_shop_item, quantity)
    }

    /// Sell `quantity` of the entry at `index`, crediting copper balance.
    pub fn sell(&mut self, index: usize, quantity: u32) -> Result<u64, ShopError> {
        if quantity == 0 {
            return Err(ShopError::InvalidQuantity);
        }
        let Some(entry) = self.shop_items.get(index) else {
            return Err(ShopError::InvalidItem);
        };
        let gain = entry
            .sell_price
            .checked_mul(u64::from(quantity))
            .ok_or(ShopError::PriceOverflow)?;
        let new_balance = self
            .player_copper
            .checked_add(gain)
            .ok_or(ShopError::PriceOverflow)?;
        self.player_copper = new_balance;
        Ok(gain)
    }

    /// Sell `quantity` of the currently selected shop entry.
    pub fn sell_selected(&mut self, quantity: u32) -> Result<u64, ShopError> {
        self.sell(self.selected_shop_item, quantity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    fn stack(id: u16, count: u32) -> Option<ItemStack> {
        Some(ItemStack::new(item(id), count))
    }

    fn sample_world() -> WorldSummary {
        WorldCreateState {
            name: "Delta".into(),
            seed: "42".into(),
            ..Default::default()
        }
        .to_summary()
        .unwrap()
    }

    #[test]
    fn content_gate_and_main_menu_destinations() {
        let mut menu = MenuController::with_content_available(false);
        assert_eq!(menu.screen, AppScreen::ContentOnboarding);
        assert!(ContentOnboarding::INSTRUCTIONS.contains("Content"));
        assert_eq!(menu.handle_back(), Some(MenuAction::QuitApp));
        assert_eq!(menu.handle_confirm(), None);
        assert!(menu.last_error.is_some());
        menu.onboarding.selected_path = Some("local/Content".into());
        assert_eq!(
            menu.handle_confirm(),
            Some(MenuAction::PrepareContent("local/Content".into()))
        );
        assert_eq!(menu.screen, AppScreen::ContentOnboarding);
        menu.set_content_available(true);
        assert_eq!(menu.screen, AppScreen::MainMenu);
        assert_eq!(menu.option_count(), 7);
        for (i, screen) in [
            AppScreen::CharacterSelect,
            AppScreen::MultiplayerMenu,
            AppScreen::Achievements,
            AppScreen::Workshop,
            AppScreen::Settings,
            AppScreen::Credits,
        ]
        .into_iter()
        .enumerate()
        {
            menu.selection = i;
            assert_eq!(menu.handle_confirm(), None);
            assert_eq!(menu.screen, screen);
            if screen == AppScreen::Credits {
                menu.advance_credits(120);
                assert_eq!(menu.credits_offset, 120);
                menu.handle_confirm();
            } else {
                menu.handle_back();
            }
            assert_eq!(menu.screen, AppScreen::MainMenu);
        }
        menu.handle_up();
        assert_eq!(menu.handle_confirm(), Some(MenuAction::QuitApp));
    }

    #[test]
    fn settings_tabs_wrap_and_return_to_pause() {
        let mut menu = MenuController::with_content_available(true);
        menu.screen = AppScreen::Pause;
        menu.open_settings();
        for tab in SettingsTab::ALL {
            assert_eq!(menu.settings_tab, tab);
            menu.handle_down();
        }
        assert_eq!(menu.settings_tab, SettingsTab::General);
        menu.handle_up();
        assert_eq!(menu.settings_tab, SettingsTab::Controls);
        menu.open_settings();
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::Pause);
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::InGame);
    }

    #[test]
    fn workshop_tabs_keep_separate_order_and_enabled_flags() {
        let mut menu = MenuController::with_content_available(true);
        menu.selection = 3;
        menu.handle_confirm();
        let pack = |name: &str| WorkshopPack {
            name: name.into(),
            enabled: false,
        };
        menu.workshop.resource_packs = vec![pack("one"), pack("two"), pack("three")];
        menu.workshop.mod_packs = vec![pack("other")];
        assert_eq!(menu.option_count(), 5);
        menu.selection = 2;
        menu.handle_confirm();
        assert!(menu.workshop.reorder(0, 2));
        assert!(!menu.workshop.reorder(2, 3));
        assert_eq!(menu.workshop.packs()[0].name, "two");
        assert!(menu.workshop.packs()[2].enabled);
        menu.selection = 1;
        menu.handle_confirm();
        assert_eq!(menu.option_count(), 3);
        assert_eq!(menu.workshop.toggle(0), Some(true));
        assert_eq!(menu.workshop.toggle(0), Some(false));
        assert_eq!(menu.workshop.toggle(1), None);
        menu.selection = 0;
        menu.handle_confirm();
        assert_eq!(menu.workshop.packs()[2].name, "one");
    }

    #[test]
    fn character_hsl_sliders_and_appearance_ranges() {
        let mut form = CharacterCreateState {
            name: "Kai".into(),
            difficulty: Difficulty::Hardcore,
            ..Default::default()
        };
        let colors = [
            Color::rgb(255, 0, 0),
            Color::rgb(255, 255, 0),
            Color::rgb(0, 255, 0),
            Color::rgb(0, 255, 255),
            Color::rgb(0, 0, 255),
            Color::rgb(255, 0, 255),
            Color::rgb(255, 0, 0),
        ];
        for (i, target) in CharacterColor::ALL.into_iter().enumerate() {
            let picker = ColorPicker::new(i as f32 / 6.0, 1.0, 0.5);
            assert_eq!(picker.to_rgb(), colors[i]);
            form.set_color(target, picker);
        }
        for (target, color) in CharacterColor::ALL.into_iter().zip(colors) {
            assert_eq!(form.color_picker(target).to_rgb(), color);
        }
        assert_eq!(
            ColorPicker::new(0.7, -1.0, 0.5).to_rgb(),
            Color::rgb(128, 128, 128)
        );
        assert_eq!(ColorPicker::new(0.7, 2.0, 2.0).to_rgb(), Color::WHITE);
        assert_eq!(ColorPicker::new(f32::NAN, 0.5, -1.0).to_rgb(), Color::BLACK);
        for rgb in [
            Color::BLACK,
            Color::WHITE,
            Color::rgb(238, 77, 121),
            Color::rgb(34, 38, 19),
        ] {
            assert_eq!(ColorPicker::from_rgb(rgb).to_rgb(), rgb);
        }
        form.set_hair_style(0);
        assert_eq!(form.hair_style, 1);
        form.set_hair_style(200);
        form.set_clothing_style(20);
        assert_eq!((form.hair_style, form.clothing_style), (165, 10));
        form.toggle_gender();
        assert!(!form.male);
        for preview in [
            PreviewAnimation::Walk,
            PreviewAnimation::Jump,
            PreviewAnimation::Idle,
        ] {
            form.cycle_preview();
            assert_eq!(form.preview_animation, preview);
        }
        form.randomize(|| 0x00_35_24_13);
        assert_eq!(form.hair_color, Color::rgb(0x13, 0x24, 0x35));
        assert_eq!(form.name, "Kai");
        assert_eq!(form.difficulty, Difficulty::Hardcore);
        assert_eq!(form.validate(), Ok(()));
        form.hair_style = 166;
        assert_eq!(form.validate(), Err(MenuError::InvalidStyle));
    }

    #[test]
    fn world_presets_sizes_and_difficulty_domains() {
        let mut form = WorldCreateState::default();
        form.randomize_name(19);
        assert!(form.validate().is_ok());
        for (index, seed) in [
            "for the worthy",
            "not the bees",
            "05162020",
            "celebrationmk10",
            "the constant",
            "no traps",
            "don't dig up",
            "get fixed boi",
        ]
        .into_iter()
        .enumerate()
        {
            assert!(form.select_secret_seed(index));
            assert_eq!(form.to_summary().unwrap().seed, seed);
        }
        assert!(!form.select_secret_seed(8));
        assert_eq!(form.seed, "get fixed boi");
        for (size, width) in [
            (WorldSize::Small, 4200),
            (WorldSize::Medium, 6400),
            (WorldSize::Large, 8400),
        ] {
            form.set_size(size);
            let summary = form.to_summary().unwrap();
            assert_eq!((summary.size, summary.width), (size, width));
        }
        form.set_evil(WorldEvil::Corruption);
        assert!(!form.to_summary().unwrap().evil_is_crimson);
        form.set_evil(WorldEvil::Crimson);
        assert!(form.to_summary().unwrap().evil_is_crimson);
        for difficulty in Difficulty::WORLD.into_iter().chain(Difficulty::CHARACTER) {
            assert_eq!(
                Difficulty::from_index(difficulty.as_index()),
                Some(difficulty)
            );
            form.difficulty = difficulty;
            assert_eq!(
                form.validate().is_ok(),
                Difficulty::WORLD.contains(&difficulty)
            );
        }
    }

    #[test]
    fn create_and_play_with_generation_failure_and_retry() {
        let mut menu = MenuController::with_content_available(true);
        menu.handle_confirm();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::CharacterCreate);
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::CharacterSelect);
        menu.handle_confirm();
        menu.character_create.name = "Lina".into();
        menu.character_create.difficulty = Difficulty::Expert;
        assert_eq!(menu.handle_confirm(), None);
        assert!(menu.last_error.is_some());
        menu.character_create.difficulty = Difficulty::Mediumcore;
        assert!(matches!(
            menu.handle_confirm(),
            Some(MenuAction::CreatePlayer(_))
        ));
        assert_eq!(menu.screen, AppScreen::CharacterSelect);
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::WorldSelect);
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::WorldCreate);
        menu.handle_down();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::WorldSelect);
        menu.handle_confirm();
        menu.world_create.name = "Delta".into();
        menu.world_create.seed = "42".into();
        assert!(matches!(
            menu.handle_confirm(),
            Some(MenuAction::CreateWorld(_))
        ));
        assert_eq!(menu.screen, AppScreen::WorldGenProgress);
        assert_eq!(menu.world_gen.world_name, "Delta");
        assert_eq!(menu.world_gen.seed, "42");
        menu.world_gen.update(-1.0, "Starting", 2.0);
        assert_eq!(menu.world_gen.progress(), 0.0);
        assert_eq!(menu.world_gen.sub_progress(), 1.0);
        menu.world_gen.update(0.75, "Terrain", f32::NAN);
        assert_eq!(menu.world_gen.progress(), 0.75);
        assert_eq!(menu.world_gen.step_label, "Terrain");
        assert_eq!(menu.world_gen.sub_progress(), 0.0);
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::WorldGenProgress);
        menu.finish_generation(Err("storage unavailable".into()));
        assert_eq!(menu.screen, AppScreen::WorldCreate);
        assert_eq!(menu.last_error.as_deref(), Some("storage unavailable"));
        assert!(menu.worlds.is_empty());
        menu.handle_confirm();
        assert_eq!(menu.world_gen.progress(), 0.0);
        menu.finish_generation(Ok(sample_world()));
        menu.finish_generation(Ok(sample_world()));
        assert_eq!(menu.worlds.len(), 1);
        assert_eq!(menu.screen, AppScreen::WorldSelect);
        assert_eq!(
            menu.handle_confirm(),
            Some(MenuAction::StartSingleplayer {
                player: "Lina".into(),
                world: "Delta".into()
            })
        );
        assert_eq!(menu.screen, AppScreen::InGame);
        menu.handle_back();
        menu.handle_down();
        assert_eq!(menu.handle_confirm(), Some(MenuAction::SaveAndExit));
        assert_eq!(menu.screen, AppScreen::MainMenu);
    }

    #[test]
    fn save_actions_validate_and_confirm_against_original_target() {
        let mut menu = MenuController::with_content_available(true);
        menu.characters = vec![
            CharacterSummary::new("Kai", Difficulty::Classic),
            CharacterSummary::new("Lin", Difficulty::Journey),
        ];
        menu.worlds.push(sample_world());
        menu.handle_confirm();
        assert!(matches!(
            menu.toggle_cloud(),
            Some(MenuAction::SetCloud { cloud: true, .. })
        ));
        assert!(matches!(
            menu.toggle_favorite(),
            Some(MenuAction::SetFavorite { favorite: true, .. })
        ));
        assert_eq!(menu.rename_selected(" "), None);
        assert_eq!(menu.characters[0].name, "Kai");
        let original = SaveTarget::Character(menu.characters[0].path_hint.clone());
        assert_eq!(
            menu.rename_selected(" K "),
            Some(MenuAction::Rename {
                save: original.clone(),
                name: "K".into()
            })
        );
        assert!(menu.request_delete());
        menu.handle_down();
        assert_eq!(menu.selection, 0);
        menu.handle_back();
        assert!(menu.pending_delete.is_none());
        assert_eq!(menu.characters.len(), 2);
        assert!(menu.request_delete());
        menu.characters.swap(0, 1);
        assert_eq!(menu.handle_confirm(), None);
        assert_eq!(menu.characters.len(), 2);
        menu.characters.swap(0, 1);
        menu.selected_character = Some(1);
        assert!(menu.request_delete());
        assert_eq!(menu.handle_confirm(), Some(MenuAction::Delete(original)));
        assert_eq!(menu.selected_character, Some(0));
        assert_eq!(menu.characters[0].name, "Lin");
        menu.handle_confirm();
        assert_eq!(menu.copy_seed(), Some(MenuAction::CopySeed("42".into())));
        assert_eq!(menu.toggle_cloud(), None);
        menu.toggle_favorite();
        assert!(menu.worlds[0].favorite);
        menu.rename_selected("Summit");
        assert_eq!(menu.worlds[0].name, "Summit");
        assert!(menu.request_delete());
        menu.handle_back();
        assert_eq!(menu.worlds.len(), 1);
        assert!(menu.request_delete());
        assert!(matches!(
            menu.handle_confirm(),
            Some(MenuAction::Delete(SaveTarget::World(_)))
        ));
        assert!(menu.worlds.is_empty());
        assert!(!menu.request_delete());
        menu.handle_up();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::CharacterSelect);
        menu.handle_up();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::MainMenu);
    }

    #[test]
    fn multiplayer_join_and_host_choose_different_destinations() {
        let mut menu = MenuController::with_content_available(true);
        menu.characters
            .push(CharacterSummary::new("Lin", Difficulty::Classic));
        menu.worlds.push(sample_world());
        menu.handle_down();
        menu.handle_confirm();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::CharacterSelect);
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::MultiplayerConnect);
        assert_eq!(menu.multiplayer.port, 7777);
        menu.multiplayer.password = "test".into();
        assert_eq!(
            menu.handle_confirm(),
            Some(MenuAction::ConnectMultiplayer {
                host: "127.0.0.1".into(),
                port: 7777,
                password: "test".into(),
            })
        );
        menu.finish_connection(Err("unavailable".into()));
        assert_eq!(menu.multiplayer.status_message, "unavailable");
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::CharacterSelect);
        menu.handle_back();
        assert_eq!(menu.screen, AppScreen::MultiplayerMenu);
        menu.handle_down();
        menu.handle_confirm();
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::WorldSelect);
        menu.handle_confirm();
        assert_eq!(menu.screen, AppScreen::MultiplayerConnect);
        menu.handle_down();
        assert_eq!(menu.handle_confirm(), None);
        assert_eq!(menu.screen, AppScreen::WorldSelect);
        menu.handle_confirm();
        assert!(menu.multiplayer.password.is_empty());
        menu.multiplayer.password = "host".into();
        menu.multiplayer.max_players = 0;
        assert_eq!(menu.handle_confirm(), None);
        assert!(menu.last_error.is_some());
        menu.multiplayer.max_players = 12;
        menu.multiplayer.port = 8000;
        assert_eq!(
            menu.handle_confirm(),
            Some(MenuAction::HostAndPlay {
                player: "Lin".into(),
                world: "Delta".into(),
                port: 8000,
                password: "host".into(),
                max_players: 12,
            })
        );
        menu.finish_connection(Ok(()));
        assert_eq!(menu.screen, AppScreen::InGame);
    }

    #[test]
    fn equipment_bounds_and_housing_tools() {
        let mut panel = EquipmentPanelState::default();
        for i in 0..3 {
            assert!(panel.select_loadout(i));
            assert_eq!(panel.loadout_index, i);
        }
        assert!(!panel.select_loadout(3));
        assert_eq!(panel.loadout_index, 2);
        assert_eq!(panel.toggle_accessory(6), Some(false));
        assert_eq!(panel.toggle_accessory(7), None);
        panel.select_housing_tool(None);
        assert!(panel.housing_query_mode);
        panel.select_housing_tool(Some(42));
        assert_eq!(panel.tab, EquipmentTab::Housing);
        assert!(!panel.housing_query_mode);
        assert_eq!(panel.selected_npc_banner, Some(42));
        panel.select_tab(EquipmentTab::Camera);
        assert_eq!(panel.selected_npc_banner, None);
    }

    #[test]
    fn npc_services_switch_and_use_supplied_recipes_and_prefixes() {
        let mut npc = NpcDialogPanelState::open(NpcId::MIN, "Sam", "Hello");
        npc.happiness_text = Some("Comfortable".into());
        npc.press_button(NpcActionButton::Happiness);
        assert_eq!(npc.dialogue, "Comfortable");
        npc.angler_quest_text = Some("Find a fish".into());
        npc.buttons.push(NpcActionButton::AnglerQuest);
        assert!(npc.press_button(NpcActionButton::AnglerQuest));
        assert_eq!(npc.dialogue, "Find a fish");
        npc.press_button(NpcActionButton::Reforge);
        assert!(!npc.reforge.can_reforge(500));
        npc.reforge.set_item(Some((7, 2)), 150);
        assert!(!npc.reforge.can_reforge(149));
        assert!(npc.reforge.can_reforge(150));
        assert!(npc.reforge.show_result(3, "Swift", 180));
        assert_eq!(npc.reforge.item_slot, Some((7, 3)));
        assert_eq!(npc.reforge.last_prefix_name, "Swift");
        assert_eq!(npc.reforge.cost_copper, 180);
        npc.press_button(NpcActionButton::Crafting);
        assert!(!npc.reforge.can_reforge(500));
        assert!(npc.guide.open);
        let recipes = [2, 1, 2]
            .map(|id| CraftRecipe::new(item(9), 1, CraftingCategory::Tools, vec![(item(id), 2)]));
        npc.guide.set_sample(Some(2), &recipes);
        assert_eq!(npc.guide.matching_recipe_indices, [0, 2]);
        npc.guide.scroll_by(5, 1);
        assert_eq!(npc.guide.scroll, 1);
        npc.guide.set_sample(None, &recipes);
        assert_eq!(npc.guide.scroll, 0);
        assert!(npc.guide.matching_recipe_indices.is_empty());
        npc.close();
        assert!(!npc.guide.open && !npc.reforge.open && !npc.shop_open);
    }

    #[test]
    fn chest_sort_and_player_restock_preserve_empty_slots_and_leftovers() {
        let mut chest = ChestPanelState::default();
        chest.open(7, "Box");
        assert!(chest.begin_rename());
        chest.rename("Tools");
        assert!(!chest.rename_mode);
        chest.chest_slots = vec![None, stack(2, 5), stack(1, 4), stack(2, 9)];
        chest.player_slots = vec![stack(2, MAX_STACK - 3), None];
        chest.sort();
        assert_eq!(
            chest.chest_slots,
            [stack(1, 4), stack(2, 9), stack(2, 5), None]
        );
        assert_eq!(chest.restock_player(), 3);
        assert_eq!(chest.player_slots, [stack(2, MAX_STACK), None]);
        assert_eq!(chest.chest_slots[1], stack(2, 6));
        chest.open_vault("Bank");
        assert_eq!(chest.vault_kind, Some("Bank"));
        assert!(!chest.begin_rename());
        chest.close();
        assert_eq!(chest.vault_kind, None);
    }

    #[test]
    fn chat_history_and_death_countdown_use_explicit_time() {
        let mut chat = ChatBoxState {
            max_visible: 2,
            ..Default::default()
        };
        for (text, ttl_ticks) in [("first", 5), ("second", 1), ("last", 3)] {
            chat.push(ChatLine {
                text: text.into(),
                color: Color::WHITE,
                ttl_ticks,
            });
        }
        assert_eq!(chat.visible_lines()[0].text, "second");
        chat.advance(2);
        assert_eq!(chat.visible_lines()[0].text, "first");
        chat.advance(u32::MAX);
        assert!(chat.visible_lines().is_empty());
        chat.open = true;
        assert_eq!(chat.visible_lines()[0].text, "second");
        assert_eq!(chat.submit(), None);
        chat.input = "hello".into();
        assert_eq!(chat.submit().as_deref(), Some("hello"));
        assert!(!chat.open && chat.input.is_empty());
        let mut death = DeathOverlayState::default();
        death.show("Fell", 333, 4);
        death.advance(3);
        assert_eq!(death.respawn_seconds, 1);
        death.advance(10);
        assert_eq!(death.respawn_seconds, 0);
        assert!(death.active);
        assert_eq!(death.coins_dropped_copper, 333);
        death.dismiss();
        assert_eq!(death, DeathOverlayState::default());
    }

    #[test]
    fn full_title_world_ingame_pause_title_flow() {
        let mut menu = MenuController::new();
        menu.characters
            .push(CharacterSummary::new("Aria", Difficulty::Classic));
        menu.worlds.push(
            WorldCreateState {
                name: "Verdania".to_owned(),
                size_idx: 1,
                difficulty: Difficulty::Expert,
                evil_mode: 1,
                seed: "seed".to_owned(),
            }
            .to_summary()
            .unwrap(),
        );

        // Title -> PlayerSelect -> WorldSelect -> InGame.
        assert_eq!(menu.screen, AppScreen::Title);
        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert_eq!(menu.screen, AppScreen::PlayerSelect);
        assert_eq!(menu.selected_character, None);

        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert_eq!(menu.selected_character, Some(0));
        assert_eq!(menu.screen, AppScreen::WorldSelect);

        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(
            action,
            Some(MenuAction::StartSingleplayer {
                player: "Aria".to_owned(),
                world: "Verdania".to_owned(),
            })
        );
        assert_eq!(menu.screen, AppScreen::InGame);
        assert_eq!(menu.selected_world, Some(0));

        // InGame Back -> Pause; Resume returns to InGame.
        assert_eq!(menu.handle_input(MenuInput::Back), None);
        assert_eq!(menu.screen, AppScreen::Pause);
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(action, Some(MenuAction::ResumeGame));
        assert_eq!(menu.screen, AppScreen::InGame);

        // Pause -> SaveAndExit -> Title.
        menu.handle_input(MenuInput::Back);
        assert_eq!(menu.screen, AppScreen::Pause);
        menu.handle_input(MenuInput::Down);
        assert_eq!(menu.selection, 1);
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(action, Some(MenuAction::SaveAndExit));
        assert_eq!(menu.screen, AppScreen::Title);
        assert_eq!(menu.selection, 0);

        // Title navigation wraps and emits QuitApp on Exit.
        menu.handle_input(MenuInput::Up);
        assert_eq!(menu.selection, 3);
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(action, Some(MenuAction::QuitApp));
    }

    #[test]
    fn character_creation_validation_and_flow() {
        assert_eq!(
            CharacterCreateState::default().validate(),
            Err(MenuError::EmptyName)
        );
        let too_long = CharacterCreateState {
            name: "abcdefghijklmnopqrstuvwxyz".to_owned(),
            ..CharacterCreateState::default()
        };
        assert_eq!(too_long.validate(), Err(MenuError::NameTooLong));
        let bad = CharacterCreateState {
            name: "bad\nname".to_owned(),
            ..CharacterCreateState::default()
        };
        assert_eq!(validate_character_create(&bad), Err(MenuError::InvalidName));

        let mut menu = MenuController::new();
        // Title -> PlayerSelect (empty -> create option) -> PlayerCreate.
        menu.handle_input(MenuInput::Confirm);
        menu.handle_input(MenuInput::Confirm);
        assert_eq!(menu.screen, AppScreen::PlayerCreate);

        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert!(menu.last_error.is_some());
        assert_eq!(menu.screen, AppScreen::PlayerCreate);

        menu.character_create.name = "Aria".to_owned();
        menu.character_create.difficulty = Difficulty::Master;
        menu.character_create.hair_style = 7;
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(
            action,
            Some(MenuAction::CreatePlayer(menu.character_create.clone()))
        );
        assert_eq!(menu.characters.len(), 1);
        assert_eq!(menu.characters[0].name, "Aria");
        assert_eq!(menu.characters[0].difficulty, Difficulty::Master);
        assert_eq!(menu.characters[0].max_life, 100);
        assert_eq!(menu.characters[0].max_mana, 20);
        assert_eq!(menu.selected_character, Some(0));
        assert_eq!(menu.screen, AppScreen::PlayerSelect);
        assert_eq!(menu.selection, 0);
    }

    #[test]
    fn world_creation_validation_and_evil_resolution() {
        let mut form = WorldCreateState::default();
        assert_eq!(form.validate(), Err(MenuError::EmptyName));

        form.name = "Yggdrasil".to_owned();
        form.size_idx = 3;
        assert_eq!(form.validate(), Err(MenuError::InvalidSize));
        form.size_idx = 2;
        form.evil_mode = 3;
        assert_eq!(form.validate(), Err(MenuError::InvalidEvilMode));
        form.evil_mode = 2;

        let summary = form.to_summary().unwrap();
        assert_eq!(summary.name, "Yggdrasil");
        assert_eq!(summary.width, 8400);
        assert_eq!(summary.height, 2400);
        assert!(summary.evil_is_crimson);
        assert!(!summary.hardmode);
        assert!(summary.path_hint.ends_with("Yggdrasil.wld"));

        assert_eq!(resolve_evil_is_crimson(1, "any", "world"), Ok(false));
        assert_eq!(resolve_evil_is_crimson(2, "any", "world"), Ok(true));
        let random_a = resolve_evil_is_crimson(0, "seed-1", "world").unwrap();
        let random_b = resolve_evil_is_crimson(0, "seed-1", "world").unwrap();
        assert_eq!(random_a, random_b);
        assert_eq!(
            resolve_evil_is_crimson(9, "seed", "world"),
            Err(MenuError::InvalidEvilMode)
        );

        // World create via controller returns WorldCreate screen and emits action.
        let mut menu = MenuController::new();
        menu.characters
            .push(CharacterSummary::new("Aria", Difficulty::Classic));
        menu.selected_character = Some(0);
        menu.screen = AppScreen::WorldCreate;
        menu.world_create = form.clone();
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(action, Some(MenuAction::CreateWorld(form)));
        assert_eq!(menu.worlds.len(), 1);
        assert_eq!(menu.worlds[0].width, 8400);
        assert_eq!(menu.screen, AppScreen::WorldSelect);

        // Select the created world and start.
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(
            action,
            Some(MenuAction::StartSingleplayer {
                player: "Aria".to_owned(),
                world: "Yggdrasil".to_owned(),
            })
        );
        assert_eq!(menu.screen, AppScreen::InGame);
    }

    #[test]
    fn multiplayer_connect_validates_host_and_port() {
        let mut menu = MenuController::new();
        menu.handle_input(MenuInput::Down);
        assert_eq!(menu.selection, 1);
        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert_eq!(menu.screen, AppScreen::MultiplayerConnect);

        menu.multiplayer.host = "   ".to_owned();
        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert_eq!(menu.last_error.as_deref(), Some("invalid server host"));
        assert_eq!(menu.screen, AppScreen::MultiplayerConnect);

        menu.multiplayer.host = "play.example.com".to_owned();
        menu.multiplayer.port = 0;
        assert_eq!(menu.handle_input(MenuInput::Confirm), None);
        assert_eq!(menu.last_error.as_deref(), Some("invalid server port"));

        menu.multiplayer.port = 7777;
        menu.multiplayer.password = "secret".to_owned();
        let action = menu.handle_input(MenuInput::Confirm);
        assert_eq!(
            action,
            Some(MenuAction::ConnectMultiplayer {
                host: "play.example.com".to_owned(),
                port: 7777,
                password: "secret".to_owned(),
            })
        );
        assert_eq!(
            menu.multiplayer.status_message,
            "Connecting to play.example.com:7777..."
        );
        assert_eq!(menu.handle_input(MenuInput::Back), None);
        assert_eq!(menu.screen, AppScreen::Title);
    }

    #[test]
    fn left_click_pick_place_merge_and_swap() {
        let dirt = 1;
        let stone = 2;
        let mut cursor = CursorStack::default();
        let mut slot = None;

        // No-op on two empty slots.
        left_click_slot(&mut cursor, &mut slot);
        assert!(cursor.item.is_none());
        assert!(slot.is_none());

        // Pick up a full stack.
        slot = stack(dirt, 25);
        left_click_slot(&mut cursor, &mut slot);
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 25)));
        assert!(slot.is_none());

        // Place it into an empty slot.
        left_click_slot(&mut cursor, &mut slot);
        assert!(cursor.item.is_none());
        assert_eq!(slot, Some(ItemStack::new(item(dirt), 25)));

        // Pick up again, then swap with a different item.
        left_click_slot(&mut cursor, &mut slot);
        let mut other = stack(stone, 8);
        left_click_slot(&mut cursor, &mut other);
        assert_eq!(cursor.item, Some(ItemStack::new(item(stone), 8)));
        assert_eq!(other, Some(ItemStack::new(item(dirt), 25)));

        // Merge matching items partially up to the max stack limit.
        let mut near_full = stack(stone, MAX_STACK - 5);
        cursor.item = stack(stone, 12);
        left_click_slot(&mut cursor, &mut near_full);
        assert_eq!(near_full, Some(ItemStack::new(item(stone), MAX_STACK)));
        assert_eq!(cursor.item, Some(ItemStack::new(item(stone), 7)));

        // Merge matching items completely.
        cursor.item = Some(ItemStack::new(item(stone), 3));
        near_full = Some(ItemStack::new(item(stone), 10));
        left_click_slot(&mut cursor, &mut near_full);
        assert!(cursor.item.is_none());
        assert_eq!(near_full, Some(ItemStack::new(item(stone), 13)));

        // Full matching slot leaves the cursor unchanged.
        cursor.item = Some(ItemStack::new(item(stone), 4));
        near_full = Some(ItemStack::new(item(stone), MAX_STACK));
        left_click_slot(&mut cursor, &mut near_full);
        assert_eq!(cursor.item, Some(ItemStack::new(item(stone), 4)));
        assert_eq!(near_full, Some(ItemStack::new(item(stone), MAX_STACK)));
    }

    #[test]
    fn right_click_splits_half_and_transfers_single_items() {
        let dirt = 1;
        let stone = 2;
        let mut cursor = CursorStack::default();
        let mut slot = stack(dirt, 5);

        // Split odd stack in half, rounded up onto the cursor.
        right_click_slot(&mut cursor, &mut slot);
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 3)));
        assert_eq!(slot, Some(ItemStack::new(item(dirt), 2)));

        // Right click on an empty slot drops one item from cursor.
        let mut empty = None;
        right_click_slot(&mut cursor, &mut empty);
        assert_eq!(empty, Some(ItemStack::new(item(dirt), 1)));
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 2)));

        // Right click on a matching slot moves one from cursor into slot.
        let mut matching = stack(dirt, 1);
        right_click_slot(&mut cursor, &mut matching);
        assert_eq!(matching, Some(ItemStack::new(item(dirt), 2)));
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 1)));

        // Right click with a different item does nothing.
        let mut different = stack(stone, 4);
        right_click_slot(&mut cursor, &mut different);
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 1)));
        assert_eq!(different, Some(ItemStack::new(item(stone), 4)));

        // Right click on an empty cursor takes a single item stack whole.
        cursor.item = None;
        let mut single = stack(dirt, 1);
        right_click_slot(&mut cursor, &mut single);
        assert_eq!(cursor.item, Some(ItemStack::new(item(dirt), 1)));
        assert!(single.is_none());
    }

    #[test]
    fn quick_stack_excludes_hotbar_and_merges_into_chest() {
        let dirt = 1;
        let stone = 2;
        let mut player = vec![None; 50];
        player[0] = stack(dirt, 10);
        player[9] = stack(stone, 5);
        player[10] = stack(dirt, 50);
        player[11] = stack(stone, 20);

        let mut chest = vec![None; 4];
        chest[0] = stack(dirt, 30);

        let moved = quick_stack_to_chest(&mut player, &mut chest);
        assert_eq!(moved, 70);
        assert_eq!(player[0], stack(dirt, 10));
        assert_eq!(player[9], stack(stone, 5));
        assert!(player[10].is_none());
        assert!(player[11].is_none());
        assert_eq!(chest[0], stack(dirt, 80));
        assert_eq!(chest[1], stack(stone, 20));
    }

    #[test]
    fn deposit_all_and_loot_all_round_trip() {
        let dirt = 1;
        let stone = 2;
        let mut player = vec![None; 4];
        let mut chest = vec![None; 4];
        player[0] = stack(dirt, 50);
        player[1] = stack(stone, 20);
        chest[0] = stack(dirt, 30);

        let moved = deposit_all_to_chest(&mut player, &mut chest);
        assert_eq!(moved, 70);
        assert!(player.iter().all(Option::is_none));
        assert_eq!(chest[0], stack(dirt, 80));
        assert_eq!(chest[1], stack(stone, 20));

        let moved = loot_all_from_chest(&mut chest, &mut player);
        assert_eq!(moved, 100);
        assert!(chest.iter().all(Option::is_none));
        assert_eq!(player[0], stack(dirt, 80));
        assert_eq!(player[1], stack(stone, 20));
    }

    #[test]
    fn chest_panel_open_rename_loot_deposit_quick_stack_and_restock() {
        let dirt = 1;
        let stone = 2;
        let mut panel = ChestPanelState::default();
        panel.open(2, "Old Name");
        assert_eq!(panel.open_chest, Some(2));
        assert_eq!(panel.name, "Old Name");
        panel.rename("Storage");
        assert_eq!(panel.name, "Storage");
        assert!(panel.toggle_restock());
        assert!(!panel.toggle_restock());

        // Restock only fills existing chest stacks, not empty slots.
        panel.chest_slots = vec![stack(dirt, 10), None];
        panel.player_slots = vec![stack(dirt, 50), stack(stone, 5)];
        let moved = panel.restock();
        assert_eq!(moved, 50);
        assert_eq!(panel.chest_slots[0], stack(dirt, 60));
        assert!(panel.chest_slots[1].is_none());
        assert!(panel.player_slots[0].is_none());
        assert_eq!(panel.player_slots[1], stack(stone, 5));

        // Quick stack uses standard 50-slot player inventory and skips hotbar.
        let mut slot_panel = ChestPanelState {
            chest_slots: vec![None; 4],
            player_slots: vec![None; 50],
            ..ChestPanelState::default()
        };
        slot_panel.player_slots[0] = stack(stone, 5);
        slot_panel.player_slots[12] = stack(stone, 7);
        let moved = slot_panel.quick_stack();
        assert_eq!(moved, 7);
        assert_eq!(slot_panel.chest_slots[0], stack(stone, 7));
        assert_eq!(slot_panel.player_slots[0], stack(stone, 5));
        assert!(slot_panel.player_slots[12].is_none());

        let moved = slot_panel.deposit_all();
        assert_eq!(moved, 5);
        assert_eq!(slot_panel.chest_slots[0], stack(stone, 12));
        let moved = slot_panel.loot_all();
        assert_eq!(moved, 12);
        assert_eq!(slot_panel.player_slots[0], stack(stone, 12));

        panel.close();
        assert_eq!(panel.open_chest, None);
        assert!(panel.cursor.is_empty());
    }

    #[test]
    fn crafting_panel_scroll_filter_and_selection() {
        let mut recipes = Vec::new();
        for id in 1..=12_u16 {
            recipes.push(CraftRecipe::new(
                item(100 + id),
                1,
                CraftingCategory::Tools,
                vec![(item(id), 2)],
            ));
        }
        for id in 13..=15_u16 {
            recipes.push(CraftRecipe::new(
                item(100 + id),
                1,
                CraftingCategory::Potions,
                vec![(item(id), 1)],
            ));
        }

        let mut panel = CraftingPanelState::new(recipes);
        assert_eq!(panel.filtered_len(), 15);
        panel.set_visible_rows(5);
        assert_eq!(panel.visible_recipes().len(), 5);
        assert_eq!(panel.selected, 0);
        assert_eq!(panel.scroll_offset, 0);

        // Move selection beyond the viewport; scroll offset follows.
        for _ in 0..5 {
            panel.select_next();
        }
        assert_eq!(panel.selected, 5);
        assert_eq!(panel.scroll_offset, 1);
        assert_eq!(panel.visible_recipes().len(), 5);
        let selected_id = panel.selected_recipe().unwrap().result.item;
        assert_eq!(selected_id, item(106));

        // Prev then wrap to the end.
        panel.select_prev();
        assert_eq!(panel.selected, 4);
        assert_eq!(panel.scroll_offset, 1);
        panel.select_prev();
        panel.select_prev();
        panel.select_prev();
        panel.select_prev();
        assert_eq!(panel.selected, 0);
        panel.select_prev();
        assert_eq!(panel.selected, 14);
        assert_eq!(panel.scroll_offset, 10);

        // Manual scroll clamps to range.
        panel.scroll_by(-3);
        assert_eq!(panel.scroll_offset, 7);
        panel.scroll_by(-100);
        assert_eq!(panel.scroll_offset, 0);
        panel.scroll_by(100);
        assert_eq!(panel.scroll_offset, 10);

        // Category filter resets selection and returns only matching recipes.
        panel.set_category(CraftingCategory::Potions);
        assert_eq!(panel.category, CraftingCategory::Potions);
        assert_eq!(panel.filtered_len(), 3);
        assert_eq!(panel.selected, 0);
        assert_eq!(panel.scroll_offset, 0);
        assert_eq!(panel.visible_recipes().len(), 3);
        let crafted = panel.craft_selected().unwrap();
        assert_eq!(crafted.result, ItemStack::new(item(113), 1));
        assert_eq!(crafted.category, CraftingCategory::Potions);
        panel.select_next();
        panel.select_next();
        panel.select_next();
        assert_eq!(panel.selected, 0);

        // Empty category safely no-ops.
        panel.set_category(CraftingCategory::Furniture);
        assert_eq!(panel.filtered_len(), 0);
        assert!(panel.craft_selected().is_none());
        panel.select_next();
        panel.select_prev();
        assert_eq!(panel.selected, 0);
    }

    #[test]
    fn npc_dialog_actions_and_shop_coin_math() {
        let merchant_id = NpcId::new(17).unwrap();
        let mut panel = NpcDialogPanelState::open(merchant_id, "Merchant", "Hello!");
        assert!(panel.active);
        assert_eq!(panel.buttons, NpcActionButton::ALL.to_vec());
        assert!(panel.press_button(NpcActionButton::Shop));
        assert!(panel.shop_open);
        assert_eq!(panel.active_action, Some(NpcActionButton::Shop));
        assert!(panel.press_button(NpcActionButton::Reforge));
        panel.buttons = vec![NpcActionButton::Shop, NpcActionButton::Close];
        assert!(!panel.press_button(NpcActionButton::Heal));

        panel.shop_items = vec![
            ShopItem::new(item(1), 1_500, 300).with_stock(3),
            ShopItem::new(item(2), 1_000_000, 200_000),
        ];
        panel.player_copper = 5_000;

        assert_eq!(panel.buy(0, 0), Err(ShopError::InvalidQuantity));
        assert_eq!(panel.buy(9, 1), Err(ShopError::InvalidItem));
        assert_eq!(panel.buy(0, 4), Err(ShopError::OutOfStock));
        assert_eq!(panel.buy(1, 1), Err(ShopError::InsufficientFunds));
        assert_eq!(panel.player_copper, 5_000);

        // 2 * 15 silver = 30 silver = 3,000 copper.
        assert_eq!(panel.buy(0, 2), Ok(3_000));
        assert_eq!(panel.player_copper, 2_000);
        assert_eq!(panel.shop_items[0].stock, Some(1));
        assert_eq!(panel.buy(0, 1), Ok(1_500));
        assert_eq!(panel.player_copper, 500);
        assert_eq!(panel.shop_items[0].stock, Some(0));
        assert_eq!(panel.buy(0, 1), Err(ShopError::OutOfStock));
        assert_eq!(panel.player_copper, 500);

        // Sell 2 for 3 silver each -> +600 copper.
        assert_eq!(panel.sell(0, 0), Err(ShopError::InvalidQuantity));
        assert_eq!(panel.sell(9, 1), Err(ShopError::InvalidItem));
        assert_eq!(panel.sell(0, 2), Ok(600));
        assert_eq!(panel.player_copper, 1_100);

        // Selected shop index buy/sell.
        panel.selected_shop_item = 1;
        assert_eq!(panel.buy_selected(1), Err(ShopError::InsufficientFunds));
        panel.player_copper = 1_001_100;
        assert_eq!(panel.buy_selected(1), Ok(1_000_000));
        assert_eq!(panel.player_copper, 1_100);
        assert_eq!(panel.sell_selected(1), Ok(200_000));
        assert_eq!(panel.player_copper, 201_100);

        // Coin denomination math round trips.
        let purse = CoinPurse {
            platinum: 1,
            gold: 2,
            silver: 3,
            copper: 4,
        };
        assert_eq!(purse.total_copper(), 1_020_304);
        assert_eq!(CoinPurse::from_copper(1_020_304), purse);
        assert_eq!(CoinPurse::from_copper(99).copper, 99);

        // Close button closes both dialogue and shop.
        assert!(panel.press_button(NpcActionButton::Close));
        assert!(!panel.active);
        assert!(!panel.shop_open);
        panel.close();
    }
}
