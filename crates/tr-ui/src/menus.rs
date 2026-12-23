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
}

impl Difficulty {
    /// Convert a zero-based difficulty index (`0..=3`) into a difficulty.
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Classic),
            1 => Some(Self::Expert),
            2 => Some(Self::Master),
            3 => Some(Self::Journey),
            _ => None,
        }
    }

    /// Zero-based difficulty index (`0..=3`).
    pub const fn as_index(self) -> u8 {
        match self {
            Self::Classic => 0,
            Self::Expert => 1,
            Self::Master => 2,
            Self::Journey => 3,
        }
    }
}

/// Summary of a saved player character shown in the character list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterSummary {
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
            path_hint: format!(".local/players/{name}.plr"),
            name,
            max_life: 100,
            max_mana: 20,
            difficulty,
        }
    }
}

/// Editable character creation form state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterCreateState {
    /// Character name.
    pub name: String,
    /// Difficulty selection.
    pub difficulty: Difficulty,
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
            hair_style: 0,
            skin_color: Color::rgb(255, 210, 170),
            hair_color: Color::rgb(90, 60, 40),
            shirt_color: Color::rgb(80, 140, 200),
            pants_color: Color::rgb(60, 60, 80),
        }
    }
}

impl CharacterCreateState {
    /// Validate this form and report the first problem found.
    pub fn validate(&self) -> Result<(), MenuError> {
        validate_name(&self.name, CHARACTER_NAME_MAX)
    }

    /// Validate and convert into a saved character summary.
    pub fn to_summary(&self) -> Result<CharacterSummary, MenuError> {
        self.validate()?;
        Ok(CharacterSummary::new(self.name.trim(), self.difficulty))
    }
}

/// Summary of a saved world shown in the world list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldSummary {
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
    /// Validate this form and report the first problem found.
    pub fn validate(&self) -> Result<(), MenuError> {
        validate_name(&self.name, WORLD_NAME_MAX)?;
        if self.size_idx > 2 {
            return Err(MenuError::InvalidSize);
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

/// Multiplayer connect form state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiplayerConnectState {
    /// Server host name or IP address.
    pub host: String,
    /// UDP port.
    pub port: u16,
    /// Optional server password.
    pub password: String,
    /// Last status or error message displayed to the player.
    pub status_message: String,
}

impl Default for MultiplayerConnectState {
    fn default() -> Self {
        Self {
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
    /// No character was selected when starting a world.
    MissingCharacter,
}

impl std::fmt::Display for MenuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::EmptyName => "name cannot be empty",
            Self::NameTooLong => "name is too long",
            Self::InvalidName => "name contains invalid characters",
            Self::InvalidSize => "invalid world size",
            Self::InvalidEvilMode => "invalid world evil mode",
            Self::SeedTooLong => "world seed is too long",
            Self::InvalidHost => "invalid server host",
            Self::InvalidPort => "invalid server port",
            Self::MissingCharacter => "select a character first",
        };
        f.write_str(message)
    }
}

impl std::error::Error for MenuError {}

/// Title/character/world/multiplayer/pause navigation state machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuController {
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

impl Default for MenuController {
    fn default() -> Self {
        Self {
            screen: AppScreen::Title,
            selection: 0,
            characters: Vec::new(),
            worlds: Vec::new(),
            character_create: CharacterCreateState::default(),
            world_create: WorldCreateState::default(),
            multiplayer: MultiplayerConnectState::default(),
            selected_character: None,
            selected_world: None,
            settings_return: AppScreen::Title,
            last_error: None,
        }
    }
}

impl MenuController {
    /// Create a controller on the title screen with empty save lists.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of selectable options on the current screen.
    pub fn option_count(&self) -> usize {
        match self.screen {
            AppScreen::Title => 4,
            AppScreen::PlayerSelect => self.characters.len() + 1,
            AppScreen::PlayerCreate => 1,
            AppScreen::WorldSelect => self.worlds.len() + 1,
            AppScreen::WorldCreate => 1,
            AppScreen::MultiplayerConnect => 3,
            AppScreen::Settings => 1,
            AppScreen::InGame => 1,
            AppScreen::Pause => 2,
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
        match self.screen {
            AppScreen::Title => match self.selection.min(3) {
                0 => {
                    self.screen = AppScreen::PlayerSelect;
                    self.selection = 0;
                    None
                }
                1 => {
                    self.screen = AppScreen::MultiplayerConnect;
                    self.selection = 0;
                    None
                }
                2 => {
                    self.settings_return = AppScreen::Title;
                    self.screen = AppScreen::Settings;
                    self.selection = 0;
                    None
                }
                _ => {
                    self.selection = 0;
                    Some(MenuAction::QuitApp)
                }
            },
            AppScreen::PlayerSelect => {
                if self.selection < self.characters.len() {
                    self.selected_character = Some(self.selection);
                    self.screen = AppScreen::WorldSelect;
                    self.selection = 0;
                } else {
                    self.character_create = CharacterCreateState::default();
                    self.screen = AppScreen::PlayerCreate;
                    self.selection = 0;
                }
                None
            }
            AppScreen::PlayerCreate => match self.character_create.to_summary() {
                Ok(summary) => {
                    let action = MenuAction::CreatePlayer(self.character_create.clone());
                    self.characters.push(summary);
                    self.selected_character = Some(self.characters.len() - 1);
                    self.screen = AppScreen::PlayerSelect;
                    self.selection = self.characters.len() - 1;
                    Some(action)
                }
                Err(error) => {
                    self.last_error = Some(error.to_string());
                    None
                }
            },
            AppScreen::WorldSelect => {
                if self.selection < self.worlds.len() {
                    let Some(character_index) = self.selected_character else {
                        self.last_error = Some(MenuError::MissingCharacter.to_string());
                        return None;
                    };
                    let Some(character) = self.characters.get(character_index) else {
                        self.last_error = Some(MenuError::MissingCharacter.to_string());
                        return None;
                    };
                    let player = character.name.clone();
                    let world = self.worlds[self.selection].name.clone();
                    self.selected_world = Some(self.selection);
                    self.screen = AppScreen::InGame;
                    self.selection = 0;
                    Some(MenuAction::StartSingleplayer { player, world })
                } else {
                    self.world_create = WorldCreateState::default();
                    self.screen = AppScreen::WorldCreate;
                    self.selection = 0;
                    None
                }
            }
            AppScreen::WorldCreate => match self.world_create.to_summary() {
                Ok(summary) => {
                    let action = MenuAction::CreateWorld(self.world_create.clone());
                    self.worlds.push(summary);
                    self.selected_world = Some(self.worlds.len() - 1);
                    self.screen = AppScreen::WorldSelect;
                    self.selection = self.worlds.len() - 1;
                    Some(action)
                }
                Err(error) => {
                    self.last_error = Some(error.to_string());
                    None
                }
            },
            AppScreen::MultiplayerConnect => match self.multiplayer.connect_action() {
                Ok(action) => {
                    self.multiplayer.status_message = format!(
                        "Connecting to {}:{}...",
                        self.multiplayer.host.trim(),
                        self.multiplayer.port
                    );
                    Some(action)
                }
                Err(error) => {
                    self.last_error = Some(error.to_string());
                    None
                }
            },
            AppScreen::Settings => None,
            AppScreen::InGame => None,
            AppScreen::Pause => match self.selection.min(1) {
                0 => {
                    self.screen = AppScreen::InGame;
                    self.selection = 0;
                    Some(MenuAction::ResumeGame)
                }
                _ => {
                    self.screen = AppScreen::Title;
                    self.selection = 0;
                    Some(MenuAction::SaveAndExit)
                }
            },
        }
    }

    /// Navigate back one screen.
    pub fn handle_back(&mut self) -> Option<MenuAction> {
        self.last_error = None;
        match self.screen {
            AppScreen::Title => {}
            AppScreen::PlayerSelect => {
                self.screen = AppScreen::Title;
                self.selection = 0;
            }
            AppScreen::PlayerCreate => {
                self.screen = AppScreen::PlayerSelect;
                self.selection = 0;
            }
            AppScreen::WorldSelect => {
                self.screen = AppScreen::PlayerSelect;
                self.selection = self.selected_character.unwrap_or(0);
            }
            AppScreen::WorldCreate => {
                self.screen = AppScreen::WorldSelect;
                self.selection = 0;
            }
            AppScreen::MultiplayerConnect => {
                self.screen = AppScreen::Title;
                self.selection = 0;
            }
            AppScreen::Settings => {
                self.screen = self.settings_return;
                self.selection = 0;
            }
            AppScreen::InGame => {
                self.screen = AppScreen::Pause;
                self.selection = 0;
            }
            AppScreen::Pause => {
                self.screen = AppScreen::InGame;
                self.selection = 0;
            }
        }
        None
    }

    /// Open Settings from the pause menu, remembering where to return.
    pub fn open_settings(&mut self) {
        self.settings_return = self.screen;
        self.screen = AppScreen::Settings;
        self.selection = 0;
        self.last_error = None;
    }

    fn move_selection(&mut self, delta: isize) {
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
    let mut moved = 0;
    for slot in player_slots.iter_mut() {
        moved += merge_stack_into_slots(slot, chest_slots, false);
    }
    moved
}

/// Chest panel state with editable name, cursor stack, and container actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChestPanelState {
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
        self.open_chest = Some(chest_index);
        self.name = name.into();
        self.cursor = CursorStack::default();
        self.restock_enabled = false;
    }

    /// Close the chest panel and clear the cursor.
    pub fn close(&mut self) {
        self.open_chest = None;
        self.cursor = CursorStack::default();
    }

    /// Replace the editable chest name.
    pub fn rename(&mut self, name: impl Into<String>) {
        self.name = name.into();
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
        match button {
            NpcActionButton::Shop => {
                self.shop_open = true;
            }
            NpcActionButton::Close => {
                self.active = false;
                self.shop_open = false;
            }
            _ => {
                self.shop_open = false;
            }
        }
        true
    }

    /// Close the dialogue and shop.
    pub fn close(&mut self) {
        self.active = false;
        self.shop_open = false;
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
