//! Vanilla interactive furniture: doors, beds, area and clickable buff
//! stations, pylon teleports, a teleporter marker, and per-player vaults.
//!
//! All behavior is deterministic and works on [`WorldTiles`] without OS I/O or
//! third-party dependencies. Tile and buff IDs match Terraria v1.4.6.2.

use alloc::vec::Vec;
use tr_core::{BuffId, IVec2, TileId};

use crate::events::WorldEvents;
use crate::inventory::ItemStack;
use crate::tiles::WorldTiles;
use crate::town::{DefaultHousingClassifier, HousingError, HousingReport, validate_housing};

// ---------------------------------------------------------------------------
// Verified Terraria v1.4.6.2 tile IDs
// ---------------------------------------------------------------------------

/// Closed ordinary door tile.
pub const CLOSED_DOOR: u16 = 10;
/// Open ordinary door tile.
pub const OPEN_DOOR: u16 = 11;
/// Closed tall gate tile.
pub const TALL_GATE_CLOSED: u16 = 388;
/// Open tall gate tile.
pub const TALL_GATE_OPEN: u16 = 389;
/// Closed trapdoor tile.
pub const TRAP_DOOR_CLOSED: u16 = 386;
/// Open trapdoor tile.
pub const TRAP_DOOR_OPEN: u16 = 387;
/// Bed tile (4x2 footprint).
pub const BED: u16 = 79;
/// Campfire tile.
pub const CAMPFIRE: u16 = 215;
/// Lantern tile (heart lantern style).
pub const HEART_LANTERN_TILE: u16 = 42;
/// Star in a Bottle tile (also uses the lantern tile family).
pub const STAR_IN_BOTTLE: u16 = 42;
/// Sunflower tile.
pub const SUNFLOWER: u16 = 27;
/// Peace Candle tile.
pub const PEACE_CANDLE: u16 = 372;
/// Water Candle tile.
pub const WATER_CANDLE: u16 = 49;
/// Bast Statue tile.
pub const BAST_STATUE: u16 = 506;
/// Garden Gnome tile.
pub const GARDEN_GNOME: u16 = 567;
/// Sharpening Station tile.
pub const SHARPENING_STATION: u16 = 377;
/// Ammo Box tile.
pub const AMMO_BOX: u16 = 287;
/// Crystal Ball tile.
pub const CRYSTAL_BALL: u16 = 125;
/// Bewitching Table tile.
pub const BEWITCHING_TABLE: u16 = 354;
/// War Table tile.
pub const WAR_TABLE: u16 = 642;
/// Slice of Cake tile.
pub const SLICE_OF_CAKE: u16 = 621;
/// Pylon tile.
pub const PYLON_TILE: u16 = 597;
/// Teleporter tile.
pub const TELEPORTER_TILE: u16 = 235;

// ---------------------------------------------------------------------------
// Verified Terraria v1.4.6.2 buff IDs
// ---------------------------------------------------------------------------

/// Cozy Fire buff from a Campfire.
pub const BUFF_COZY_FIRE: u16 = 87;
/// Heart Lamp buff.
pub const BUFF_HEART_LAMP: u16 = 89;
/// Happy! buff from a Sunflower.
pub const BUFF_HAPPY: u16 = 146;
/// Peaceful buff from a Peace Candle.
pub const BUFF_PEACE_CANDLE: u16 = 157;
/// Water Candle buff.
pub const BUFF_WATER_CANDLE: u16 = 86;
/// Bast Defense buff from a Bast Statue.
pub const BUFF_BAST_DEFENSE: u16 = 215;
/// Sharpened buff from a Sharpening Station.
pub const BUFF_SHARPENED: u16 = 159;
/// Ammo Box buff.
pub const BUFF_AMMO_BOX: u16 = 93;
/// Clairvoyance buff from a Crystal Ball.
pub const BUFF_CLAIRVOYANCE: u16 = 29;
/// Bewitched buff from a Bewitching Table.
pub const BUFF_BEWITCHED: u16 = 150;
/// War Table buff.
pub const BUFF_WAR_TABLE: u16 = 348;
/// Sugar Rush buff from a Slice of Cake.
pub const BUFF_SUGAR_RUSH: u16 = 192;
/// Star in a Bottle buff.
pub const BUFF_STAR_IN_BOTTLE: u16 = 158;

// ---------------------------------------------------------------------------
// Common errors and helpers
// ---------------------------------------------------------------------------

/// Errors returned by furniture interactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FurnitureError {
    /// A position lies outside the world grid.
    OutOfBounds,
    /// The target cell is not a togglable door, gate, or trapdoor.
    NotDoor,
    /// The target cell is not a bed tile.
    NotBed,
    /// The room around the bed failed vanilla housing validation.
    InvalidHousing(HousingError),
    /// The target cell is not a clickable buff station.
    NotBuffStation,
    /// The target cell is not a pylon tile.
    NotPylon,
    /// A pylon of this kind is already registered.
    DuplicatePylon(PylonKind),
    /// No source pylon of this kind is registered.
    SourcePylonMissing(PylonKind),
    /// No destination pylon of this kind is registered.
    DestinationPylonMissing(PylonKind),
    /// Source and destination pylon kinds are identical.
    SamePylon,
    /// Pylons cannot be used while a boss is active.
    BossActive,
    /// Pylons cannot be used while an invasion is active.
    InvasionActive,
    /// The player is not close enough to interact with the source pylon.
    PlayerTooFarFromPylon,
    /// The source pylon is not in a matching biome.
    SourceBiomeMismatch,
    /// The destination pylon is not in a matching biome.
    DestinationBiomeMismatch,
    /// Too few town NPCs are near the destination pylon.
    InsufficientTownNpcs(usize),
}

const fn tile_id(raw: u16) -> TileId {
    match TileId::new(raw) {
        Ok(id) => id,
        Err(_) => TileId::MIN,
    }
}

const fn buff_id(raw: u16) -> BuffId {
    match BuffId::new(raw) {
        Ok(id) => id,
        Err(_) => BuffId::MIN,
    }
}

// ---------------------------------------------------------------------------
// Doors, tall gates, and trapdoors
// ---------------------------------------------------------------------------

/// Togglable vertical door family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DoorKind {
    /// Ordinary 1x3 wooden door (`10 <-> 11`).
    Door,
    /// Tall gate (`388 <-> 389`).
    TallGate,
    /// Trapdoor (`386 <-> 387`).
    TrapDoor,
}

impl DoorKind {
    /// Tile ID while closed.
    pub const fn closed_tile(self) -> u16 {
        match self {
            Self::Door => CLOSED_DOOR,
            Self::TallGate => TALL_GATE_CLOSED,
            Self::TrapDoor => TRAP_DOOR_CLOSED,
        }
    }

    /// Tile ID while open.
    pub const fn open_tile(self) -> u16 {
        match self {
            Self::Door => OPEN_DOOR,
            Self::TallGate => TALL_GATE_OPEN,
            Self::TrapDoor => TRAP_DOOR_OPEN,
        }
    }

    /// Classify a door-family tile as `(kind, is_open)`.
    pub const fn from_tile(tile: u16) -> Option<(Self, bool)> {
        match tile {
            CLOSED_DOOR => Some((Self::Door, false)),
            OPEN_DOOR => Some((Self::Door, true)),
            TALL_GATE_CLOSED => Some((Self::TallGate, false)),
            TALL_GATE_OPEN => Some((Self::TallGate, true)),
            TRAP_DOOR_CLOSED => Some((Self::TrapDoor, false)),
            TRAP_DOOR_OPEN => Some((Self::TrapDoor, true)),
            _ => None,
        }
    }
}

/// Result of a door toggle request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DoorToggle {
    /// The door segment is now open.
    Opened,
    /// The door segment is now closed.
    Closed,
    /// Automatic check left the door in its current state.
    Unchanged,
}

/// Player distance at or below which [`auto_door_check`] opens a closed door.
pub const AUTO_DOOR_OPEN_RANGE: i32 = 3;
/// Player distance above which [`auto_door_check`] closes an open door.
pub const AUTO_DOOR_CLOSE_RANGE: i32 = 5;

fn door_segment_bounds(world: &WorldTiles, position: IVec2, kind: DoorKind) -> Option<(i32, i32)> {
    let closed = kind.closed_tile();
    let open = kind.open_tile();
    let matches = |y: i32| {
        world
            .get(IVec2::new(position.x, y))
            .and_then(|cell| cell.active)
            .is_some_and(|tile| tile.get() == closed || tile.get() == open)
    };
    if !matches(position.y) {
        return None;
    }
    let mut top = position.y;
    while matches(top.saturating_sub(1)) {
        top -= 1;
    }
    let mut bottom = position.y;
    while matches(bottom.saturating_add(1)) {
        bottom += 1;
    }
    Some((top, bottom))
}

/// Toggle a door, tall gate, or trapdoor column at `position`.
///
/// `position` may be any cell in the vertical segment. Every cell in the
/// contiguous segment is switched together and dirty tracking is preserved by
/// [`WorldTiles::set_tile`].
pub fn toggle_door(world: &mut WorldTiles, position: IVec2) -> Result<DoorToggle, FurnitureError> {
    if !world.in_bounds(position) {
        return Err(FurnitureError::OutOfBounds);
    }
    let tile = world
        .get(position)
        .and_then(|cell| cell.active)
        .ok_or(FurnitureError::NotDoor)?;
    let (kind, was_open) = DoorKind::from_tile(tile.get()).ok_or(FurnitureError::NotDoor)?;
    let (top, bottom) =
        door_segment_bounds(world, position, kind).ok_or(FurnitureError::NotDoor)?;
    let target_raw = if was_open {
        kind.closed_tile()
    } else {
        kind.open_tile()
    };
    let target = tile_id(target_raw);
    for y in top..=bottom {
        world.set_tile(IVec2::new(position.x, y), target);
    }
    Ok(if was_open {
        DoorToggle::Closed
    } else {
        DoorToggle::Opened
    })
}

/// Automatically open a nearby closed door or close a far-away open door.
///
/// Distance is Chebyshev distance from the player tile to the door segment.
/// A door opens when the player is within [`AUTO_DOOR_OPEN_RANGE`] and closes
/// when the player moves beyond [`AUTO_DOOR_CLOSE_RANGE`].
pub fn auto_door_check(
    world: &mut WorldTiles,
    door_position: IVec2,
    player_position: IVec2,
) -> Result<DoorToggle, FurnitureError> {
    if !world.in_bounds(door_position) {
        return Err(FurnitureError::OutOfBounds);
    }
    let tile = world
        .get(door_position)
        .and_then(|cell| cell.active)
        .ok_or(FurnitureError::NotDoor)?;
    let (kind, is_open) = DoorKind::from_tile(tile.get()).ok_or(FurnitureError::NotDoor)?;
    let (top, bottom) =
        door_segment_bounds(world, door_position, kind).ok_or(FurnitureError::NotDoor)?;
    let dx = (player_position.x - door_position.x).abs();
    let dy = if player_position.y < top {
        top - player_position.y
    } else if player_position.y > bottom {
        player_position.y - bottom
    } else {
        0
    };
    let distance = dx.max(dy);
    let should_toggle = (!is_open && distance <= AUTO_DOOR_OPEN_RANGE)
        || (is_open && distance > AUTO_DOOR_CLOSE_RANGE);
    if should_toggle {
        toggle_door(world, door_position)
    } else {
        Ok(DoorToggle::Unchanged)
    }
}

// ---------------------------------------------------------------------------
// Beds and sleeping
// ---------------------------------------------------------------------------

/// Per-player bed state tracked by the simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BedState {
    /// Last validated respawn tile set by a bed, if any.
    pub spawn_point: Option<IVec2>,
    /// Whether the player is currently asleep.
    pub sleeping: bool,
}

impl BedState {
    /// Construct an unset, awake bed state.
    pub const fn new() -> Self {
        Self {
            spawn_point: None,
            sleeping: false,
        }
    }
}

/// Successful bed interaction details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BedInteraction {
    /// Spawn tile now stored in the player's bed state.
    pub spawn_point: IVec2,
    /// Whether the player is asleep after this interaction.
    pub sleeping: bool,
    /// Housing report produced while validating the room.
    pub housing: HousingReport,
}

/// Active world hazards that interrupt sleep and pylon travel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldHazards {
    /// Blood Moon is active.
    pub blood_moon: bool,
    /// Solar Eclipse is active.
    pub solar_eclipse: bool,
    /// A boss is currently alive.
    pub boss_active: bool,
    /// An invasion is currently running.
    pub invasion_active: bool,
}

impl WorldHazards {
    /// Construct a hazard-free world state.
    pub const fn new() -> Self {
        Self {
            blood_moon: false,
            solar_eclipse: false,
            boss_active: false,
            invasion_active: false,
        }
    }

    /// Derive hazard flags from the world clock events and boss state.
    pub fn from_events(events: &WorldEvents, boss_active: bool) -> Self {
        Self {
            blood_moon: events.blood_moon,
            solar_eclipse: events.solar_eclipse,
            boss_active,
            invasion_active: events.invasion.is_active(),
        }
    }

    /// Whether sleep acceleration must be interrupted.
    pub const fn blocks_sleep(self) -> bool {
        self.blood_moon || self.solar_eclipse || self.boss_active || self.invasion_active
    }

    /// Whether pylon teleportation must be blocked.
    pub const fn blocks_pylon(self) -> bool {
        self.boss_active || self.invasion_active
    }
}

/// Vanilla sleep time multiplier while sleeping safely.
pub const SLEEP_TIME_MULTIPLIER: f64 = 5.0;

/// Interact with a bed: validate the room, set the respawn point, and toggle
/// sleeping.
///
/// The room is validated with [`validate_housing`] starting from the player's
/// tile. On success `state.spawn_point` is set to the player's tile (matching
/// vanilla bed respawn placement) and `state.sleeping` toggles.
pub fn interact_bed(
    world: &WorldTiles,
    player: IVec2,
    bed: IVec2,
    state: &mut BedState,
) -> Result<BedInteraction, FurnitureError> {
    if !world.in_bounds(player) || !world.in_bounds(bed) {
        return Err(FurnitureError::OutOfBounds);
    }
    let bed_tile = world
        .get(bed)
        .and_then(|cell| cell.active)
        .ok_or(FurnitureError::NotBed)?;
    if bed_tile.get() != BED {
        return Err(FurnitureError::NotBed);
    }
    let housing = validate_housing(world, player, &DefaultHousingClassifier)
        .map_err(FurnitureError::InvalidHousing)?;
    state.spawn_point = Some(player);
    state.sleeping = !state.sleeping;
    Ok(BedInteraction {
        spawn_point: player,
        sleeping: state.sleeping,
        housing,
    })
}

/// Return the world clock multiplier for the player's current sleep state.
///
/// Returns [`SLEEP_TIME_MULTIPLIER`] (`5.0`) while sleeping without hazards,
/// and `1.0` while awake or while sleep is interrupted by a Blood Moon, Solar
/// Eclipse, boss, or invasion.
pub fn sleep_time_multiplier(state: &BedState, hazards: &WorldHazards) -> f64 {
    if state.sleeping && !hazards.blocks_sleep() {
        SLEEP_TIME_MULTIPLIER
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// Area buff tiles
// ---------------------------------------------------------------------------

/// Half-width in tiles of the vanilla area-buff scan rectangle (~85 wide).
pub const AREA_BUFF_RADIUS_X: i32 = 42;
/// Half-height in tiles of the vanilla area-buff scan rectangle (~62 high).
pub const AREA_BUFF_RADIUS_Y: i32 = 31;
/// Defense granted by a nearby Bast Statue.
pub const BAST_STATUE_DEFENSE_BONUS: i32 = 5;
/// Luck granted by a nearby Garden Gnome.
pub const GARDEN_GNOME_LUCK_BONUS: f32 = 0.2;

/// Result of scanning nearby area-buff furniture around a player.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaBuffScan {
    /// Active area buffs in deterministic order.
    pub buffs: Vec<BuffId>,
    /// Whether a Campfire is in range.
    pub campfire: bool,
    /// Whether a Sunflower is in range.
    pub sunflower: bool,
    /// Whether a Peace Candle is in range.
    pub peace_candle: bool,
    /// Whether a Water Candle is in range.
    pub water_candle: bool,
    /// Whether a Bast Statue is in range.
    pub bast_statue: bool,
    /// Whether a Garden Gnome is in range.
    pub garden_gnome: bool,
    /// Defense bonus from nearby furniture.
    pub defense_bonus: i32,
    /// Luck bonus from nearby furniture.
    pub luck_bonus: f32,
}

impl Default for AreaBuffScan {
    fn default() -> Self {
        Self {
            buffs: Vec::new(),
            campfire: false,
            sunflower: false,
            peace_candle: false,
            water_candle: false,
            bast_statue: false,
            garden_gnome: false,
            defense_bonus: 0,
            luck_bonus: 0.0,
        }
    }
}

impl AreaBuffScan {
    /// Whether a specific buff is present in this scan.
    pub fn has_buff(&self, buff: BuffId) -> bool {
        self.buffs.contains(&buff)
    }
}

/// Scan the vanilla area-buff rectangle around `player`.
///
/// Duplicate furniture of the same kind grants only one buff. A Garden Gnome
/// contributes its `+0.2` luck bonus, and a Bast Statue contributes `+5`
/// defense.
pub fn scan_area_buffs(world: &WorldTiles, player: IVec2) -> AreaBuffScan {
    let mut scan = AreaBuffScan::default();
    if world.is_empty() {
        return scan;
    }
    let min_x = player.x.saturating_sub(AREA_BUFF_RADIUS_X);
    let max_x = player.x.saturating_add(AREA_BUFF_RADIUS_X);
    let min_y = player.y.saturating_sub(AREA_BUFF_RADIUS_Y);
    let max_y = player.y.saturating_add(AREA_BUFF_RADIUS_Y);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let Some(tile) = world.get(IVec2::new(x, y)).and_then(|cell| cell.active) else {
                continue;
            };
            match tile.get() {
                CAMPFIRE => scan.campfire = true,
                SUNFLOWER => scan.sunflower = true,
                PEACE_CANDLE => scan.peace_candle = true,
                WATER_CANDLE => scan.water_candle = true,
                BAST_STATUE => scan.bast_statue = true,
                GARDEN_GNOME => scan.garden_gnome = true,
                _ => {}
            }
        }
    }
    if scan.campfire {
        scan.buffs.push(buff_id(BUFF_COZY_FIRE));
    }
    if scan.sunflower {
        scan.buffs.push(buff_id(BUFF_HAPPY));
    }
    if scan.peace_candle {
        scan.buffs.push(buff_id(BUFF_PEACE_CANDLE));
    }
    if scan.water_candle {
        scan.buffs.push(buff_id(BUFF_WATER_CANDLE));
    }
    if scan.bast_statue {
        scan.buffs.push(buff_id(BUFF_BAST_DEFENSE));
        scan.defense_bonus = BAST_STATUE_DEFENSE_BONUS;
    }
    if scan.garden_gnome {
        scan.luck_bonus = GARDEN_GNOME_LUCK_BONUS;
    }
    scan
}

// ---------------------------------------------------------------------------
// Clickable buff stations
// ---------------------------------------------------------------------------

/// Duration semantics for a clickable station buff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuffDuration {
    /// Persists until death or being overwritten/refreshed.
    UntilDeathOrOverwrite,
    /// Timed duration in simulation ticks at 60 Hz.
    Ticks(u32),
}

/// Slice of Cake Sugar Rush duration: two minutes at 60 Hz.
pub const SUGAR_RUSH_DURATION_TICKS: u32 = 2 * 60 * 60;

/// Map a clickable station tile to the buff it grants.
pub fn station_buff(tile: TileId) -> Option<BuffId> {
    match tile.get() {
        SHARPENING_STATION => Some(buff_id(BUFF_SHARPENED)),
        AMMO_BOX => Some(buff_id(BUFF_AMMO_BOX)),
        CRYSTAL_BALL => Some(buff_id(BUFF_CLAIRVOYANCE)),
        BEWITCHING_TABLE => Some(buff_id(BUFF_BEWITCHED)),
        WAR_TABLE => Some(buff_id(BUFF_WAR_TABLE)),
        SLICE_OF_CAKE => Some(buff_id(BUFF_SUGAR_RUSH)),
        _ => None,
    }
}

/// Duration semantics for a clickable station tile.
pub fn station_buff_duration(tile: TileId) -> Option<BuffDuration> {
    match tile.get() {
        SLICE_OF_CAKE => Some(BuffDuration::Ticks(SUGAR_RUSH_DURATION_TICKS)),
        SHARPENING_STATION | AMMO_BOX | CRYSTAL_BALL | BEWITCHING_TABLE | WAR_TABLE => {
            Some(BuffDuration::UntilDeathOrOverwrite)
        }
        _ => None,
    }
}

/// Interact with a clickable buff station at `position`.
///
/// Validates the tile, grants its buff, and refreshes/overwrites any existing
/// entry for the same buff while leaving other station buffs intact.
pub fn interact_buff_station(
    world: &WorldTiles,
    position: IVec2,
    active_buffs: &mut Vec<BuffId>,
) -> Result<BuffId, FurnitureError> {
    if !world.in_bounds(position) {
        return Err(FurnitureError::OutOfBounds);
    }
    let tile = world
        .get(position)
        .and_then(|cell| cell.active)
        .ok_or(FurnitureError::NotBuffStation)?;
    let buff = station_buff(tile).ok_or(FurnitureError::NotBuffStation)?;
    active_buffs.retain(|existing| *existing != buff);
    active_buffs.push(buff);
    Ok(buff)
}

// ---------------------------------------------------------------------------
// Pylon network and teleportation
// ---------------------------------------------------------------------------

/// How close a player must be to the source pylon to teleport.
pub const PYLON_INTERACTION_RANGE: i32 = 5;
/// Horizontal half-width in tiles for counting town NPCs near a destination.
pub const PYLON_NPC_RADIUS_X: i32 = 42;
/// Vertical half-height in tiles for counting town NPCs near a destination.
pub const PYLON_NPC_RADIUS_Y: i32 = 31;
/// Town NPC count required near a non-universal destination pylon.
pub const PYLON_REQUIRED_TOWN_NPCS: usize = 2;

/// Vanilla pylon and biome kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PylonKind {
    /// Forest pylon / surface forest biome.
    Forest,
    /// Jungle pylon / jungle biome.
    Jungle,
    /// Hallow pylon / hallow biome.
    Hallow,
    /// Cavern pylon / cavern biome.
    Cavern,
    /// Ocean pylon / ocean biome.
    Ocean,
    /// Desert pylon / desert biome.
    Desert,
    /// Snow pylon / snow biome.
    Snow,
    /// Mushroom pylon / glowing mushroom biome.
    Mushroom,
    /// Universal pylon, which works in any biome without town NPCs.
    Universal,
}

impl PylonKind {
    /// Every pylon kind in vanilla order.
    pub const ALL: [Self; 9] = [
        Self::Forest,
        Self::Jungle,
        Self::Hallow,
        Self::Cavern,
        Self::Ocean,
        Self::Desert,
        Self::Snow,
        Self::Mushroom,
        Self::Universal,
    ];

    /// Whether this is the Universal Pylon.
    pub const fn is_universal(self) -> bool {
        matches!(self, Self::Universal)
    }

    /// Whether a pylon of this kind is valid in the given biome.
    pub fn matches_biome(self, biome: Self) -> bool {
        self.is_universal() || self == biome
    }
}

/// A placed pylon registered in the world's pylon network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PylonRecord {
    /// Pylon kind.
    pub kind: PylonKind,
    /// Tile position of the pylon anchor.
    pub tile: IVec2,
}

impl PylonRecord {
    /// Construct a pylon record.
    pub const fn new(kind: PylonKind, tile: IVec2) -> Self {
        Self { kind, tile }
    }
}

/// World pylon registry enforcing at most one pylon per kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PylonNetwork {
    pylons: Vec<PylonRecord>,
}

impl PylonNetwork {
    /// Construct an empty pylon network.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a pylon after verifying a pylon tile exists at `tile`.
    pub fn register(
        &mut self,
        world: &WorldTiles,
        kind: PylonKind,
        tile: IVec2,
    ) -> Result<(), FurnitureError> {
        if !world.in_bounds(tile) {
            return Err(FurnitureError::OutOfBounds);
        }
        match world.get(tile).and_then(|cell| cell.active) {
            Some(tile_id) if tile_id.get() == PYLON_TILE => {}
            _ => return Err(FurnitureError::NotPylon),
        }
        self.register_record(PylonRecord::new(kind, tile))
    }

    /// Register an already-validated pylon record, rejecting duplicate kinds.
    pub fn register_record(&mut self, record: PylonRecord) -> Result<(), FurnitureError> {
        if self
            .pylons
            .iter()
            .any(|existing| existing.kind == record.kind)
        {
            return Err(FurnitureError::DuplicatePylon(record.kind));
        }
        self.pylons.push(record);
        Ok(())
    }

    /// Remove and return the pylon of `kind`, if registered.
    pub fn remove(&mut self, kind: PylonKind) -> Option<PylonRecord> {
        let index = self.pylons.iter().position(|record| record.kind == kind)?;
        Some(self.pylons.remove(index))
    }

    /// Look up the registered pylon of `kind`.
    pub fn get(&self, kind: PylonKind) -> Option<PylonRecord> {
        self.pylons
            .iter()
            .copied()
            .find(|record| record.kind == kind)
    }

    /// All registered pylon records in registration order.
    pub fn records(&self) -> &[PylonRecord] {
        &self.pylons
    }

    /// Number of registered pylons.
    pub fn len(&self) -> usize {
        self.pylons.len()
    }

    /// Whether no pylons are registered.
    pub fn is_empty(&self) -> bool {
        self.pylons.is_empty()
    }
}

/// Inputs needed to validate one pylon teleport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PylonTeleportContext<'a> {
    /// Player tile position used for source proximity checks.
    pub player_tile: IVec2,
    /// Biome containing the source pylon.
    pub source_biome: PylonKind,
    /// Biome containing the destination pylon.
    pub destination_biome: PylonKind,
    /// Town NPC tile positions in the world.
    pub town_npc_tiles: &'a [IVec2],
    /// Active hazards blocking travel.
    pub hazards: WorldHazards,
}

impl<'a> PylonTeleportContext<'a> {
    /// Construct teleport context from explicit pieces.
    pub fn new(
        player_tile: IVec2,
        source_biome: PylonKind,
        destination_biome: PylonKind,
        town_npc_tiles: &'a [IVec2],
        hazards: WorldHazards,
    ) -> Self {
        Self {
            player_tile,
            source_biome,
            destination_biome,
            town_npc_tiles,
            hazards,
        }
    }
}

/// Count town NPCs within the pylon town rectangle around `pylon_tile`.
pub fn count_nearby_town_npcs(pylon_tile: IVec2, town_npc_tiles: &[IVec2]) -> usize {
    town_npc_tiles
        .iter()
        .filter(|npc| {
            (npc.x - pylon_tile.x).abs() <= PYLON_NPC_RADIUS_X
                && (npc.y - pylon_tile.y).abs() <= PYLON_NPC_RADIUS_Y
        })
        .count()
}

/// Validate a pylon teleport and return the destination tile.
///
/// Checks require both pylons to be registered, distinct kinds, no active boss
/// or invasion, the player within [`PYLON_INTERACTION_RANGE`] of the source
/// pylon, matching biome for both pylon kinds, and at least two nearby town
/// NPCs around the destination unless it is a Universal Pylon.
pub fn try_teleport_pylon(
    network: &PylonNetwork,
    source: PylonKind,
    destination: PylonKind,
    context: &PylonTeleportContext<'_>,
) -> Result<IVec2, FurnitureError> {
    let source_record = network
        .get(source)
        .ok_or(FurnitureError::SourcePylonMissing(source))?;
    let destination_record = network
        .get(destination)
        .ok_or(FurnitureError::DestinationPylonMissing(destination))?;
    if source == destination {
        return Err(FurnitureError::SamePylon);
    }
    if context.hazards.boss_active {
        return Err(FurnitureError::BossActive);
    }
    if context.hazards.invasion_active {
        return Err(FurnitureError::InvasionActive);
    }
    let dx = (context.player_tile.x - source_record.tile.x).abs();
    let dy = (context.player_tile.y - source_record.tile.y).abs();
    if dx.max(dy) > PYLON_INTERACTION_RANGE {
        return Err(FurnitureError::PlayerTooFarFromPylon);
    }
    if !source.matches_biome(context.source_biome) {
        return Err(FurnitureError::SourceBiomeMismatch);
    }
    if !destination.matches_biome(context.destination_biome) {
        return Err(FurnitureError::DestinationBiomeMismatch);
    }
    if !destination.is_universal() {
        let nearby = count_nearby_town_npcs(destination_record.tile, context.town_npc_tiles);
        if nearby < PYLON_REQUIRED_TOWN_NPCS {
            return Err(FurnitureError::InsufficientTownNpcs(nearby));
        }
    }
    Ok(destination_record.tile)
}

// ---------------------------------------------------------------------------
// Per-player personal storage vaults
// ---------------------------------------------------------------------------

/// Slot count in each personal storage bank.
pub const PERSONAL_STORAGE_SLOTS: usize = 40;

/// One 40-slot personal storage bank.
pub type VaultBank = [Option<ItemStack>; PERSONAL_STORAGE_SLOTS];

/// The four independent personal storage banks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VaultKind {
    /// Piggy Bank.
    PiggyBank,
    /// Safe.
    Safe,
    /// Defender's Forge.
    DefendersForge,
    /// Void Vault.
    VoidVault,
}

impl VaultKind {
    /// Every personal storage bank.
    pub const ALL: [Self; 4] = [
        Self::PiggyBank,
        Self::Safe,
        Self::DefendersForge,
        Self::VoidVault,
    ];
}

/// Per-player personal storage with four separate 40-slot banks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalStorage {
    /// Piggy Bank bank.
    pub piggy_bank: VaultBank,
    /// Safe bank.
    pub safe: VaultBank,
    /// Defender's Forge bank.
    pub defenders_forge: VaultBank,
    /// Void Vault bank.
    pub void_vault: VaultBank,
}

impl Default for PersonalStorage {
    fn default() -> Self {
        Self {
            piggy_bank: [None; PERSONAL_STORAGE_SLOTS],
            safe: [None; PERSONAL_STORAGE_SLOTS],
            defenders_forge: [None; PERSONAL_STORAGE_SLOTS],
            void_vault: [None; PERSONAL_STORAGE_SLOTS],
        }
    }
}

impl PersonalStorage {
    /// Construct empty personal storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrow one storage bank by kind.
    pub fn bank(&self, kind: VaultKind) -> &VaultBank {
        match kind {
            VaultKind::PiggyBank => &self.piggy_bank,
            VaultKind::Safe => &self.safe,
            VaultKind::DefendersForge => &self.defenders_forge,
            VaultKind::VoidVault => &self.void_vault,
        }
    }

    /// Mutably borrow one storage bank by kind.
    pub fn bank_mut(&mut self, kind: VaultKind) -> &mut VaultBank {
        match kind {
            VaultKind::PiggyBank => &mut self.piggy_bank,
            VaultKind::Safe => &mut self.safe,
            VaultKind::DefendersForge => &mut self.defenders_forge,
            VaultKind::VoidVault => &mut self.void_vault,
        }
    }

    /// Deposit as much of `stack` as possible into a bank.
    ///
    /// Existing matching stacks are filled first (respecting prefix and max
    /// stack size), then empty slots in slot order. Returns the number of
    /// items moved and leaves any remainder in `stack`.
    pub fn deposit(&mut self, kind: VaultKind, stack: &mut ItemStack) -> u16 {
        if stack.is_empty() || stack.max_stack == 0 {
            return 0;
        }
        let bank = self.bank_mut(kind);
        let mut moved_total = merge_into_existing(bank, stack);
        for slot in bank.iter_mut() {
            if stack.is_empty() {
                break;
            }
            if slot.is_some() {
                continue;
            }
            let moved = stack.stack.min(stack.max_stack);
            if moved == 0 {
                break;
            }
            let mut placed = *stack;
            placed.stack = moved;
            *slot = Some(placed);
            stack.stack -= moved;
            if stack.stack == 0 {
                stack.favorited = false;
            }
            moved_total = moved_total.saturating_add(moved);
        }
        moved_total
    }

    /// Withdraw up to `amount` items from one bank slot.
    ///
    /// Returns `None` for an invalid slot, empty slot, or zero amount. Empty
    /// slots are cleared after a full withdrawal.
    pub fn withdraw(&mut self, kind: VaultKind, slot: usize, amount: u16) -> Option<ItemStack> {
        let bank = self.bank_mut(kind);
        let entry = bank.get_mut(slot)?;
        let taken = entry.as_mut()?.take(amount)?;
        if entry.as_ref().is_some_and(|remaining| remaining.is_empty()) {
            *entry = None;
        }
        Some(taken)
    }

    /// Withdraw an entire slot stack.
    pub fn withdraw_stack(&mut self, kind: VaultKind, slot: usize) -> Option<ItemStack> {
        let bank = self.bank_mut(kind);
        let entry = bank.get_mut(slot)?;
        let taken = entry.take()?;
        Some(taken)
    }

    /// Merge items into matching existing stacks without using empty slots.
    pub fn quick_stack(&mut self, kind: VaultKind, stack: &mut ItemStack) -> u16 {
        if stack.is_empty() || stack.max_stack == 0 {
            return 0;
        }
        let bank = self.bank_mut(kind);
        merge_into_existing(bank, stack)
    }

    /// Void Vault overflow helper: deposit an overflowing pickup stack into
    /// the Void Vault bank.
    pub fn void_vault_auto_pickup(&mut self, stack: &mut ItemStack) -> u16 {
        self.deposit(VaultKind::VoidVault, stack)
    }
}

fn merge_into_existing(bank: &mut VaultBank, stack: &mut ItemStack) -> u16 {
    let mut moved_total = 0u16;
    for slot in bank.iter_mut() {
        if stack.is_empty() {
            break;
        }
        if let Some(existing) = slot.as_mut() {
            if existing.can_stack_with(stack) {
                let moved = existing.merge_from(stack);
                moved_total = moved_total.saturating_add(moved);
            }
        }
    }
    moved_total
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use tr_core::{ItemId, WallId};

    fn tile(raw: u16) -> TileId {
        TileId::new(raw).unwrap()
    }

    fn wall(raw: u16) -> WallId {
        WallId::new(raw).unwrap()
    }

    fn buff(raw: u16) -> BuffId {
        BuffId::new(raw).unwrap()
    }

    fn item(raw: u16, stack: u16, max_stack: u16) -> ItemStack {
        ItemStack::new(ItemId::new(raw).unwrap(), stack, max_stack)
    }

    fn active_at(world: &WorldTiles, x: i32, y: i32) -> Option<TileId> {
        world.get(IVec2::new(x, y)).and_then(|cell| cell.active)
    }

    fn room_with_bed() -> (WorldTiles, IVec2, IVec2) {
        let mut world = WorldTiles::new(10, 10);
        let (ox, oy) = (2usize, 2usize);
        let interior_w = 6usize;
        let interior_h = 6usize;
        for y in oy..oy + interior_h + 2 {
            for x in ox..ox + interior_w + 2 {
                let border =
                    x == ox || x == ox + interior_w + 1 || y == oy || y == oy + interior_h + 1;
                let pos = IVec2::new(x as i32, y as i32);
                if border {
                    world.set_tile(pos, tile(1));
                } else {
                    world.set_wall(pos, Some(wall(1)));
                }
            }
        }
        world.set_tile(
            IVec2::new((ox + interior_w / 2) as i32, (oy + interior_h + 1) as i32),
            tile(CLOSED_DOOR),
        );
        let ix = (ox + 1) as i32;
        let iy = (oy + 1) as i32;
        let bottom = iy + interior_h as i32 - 1;
        world.set_tile(IVec2::new(ix, iy), tile(4));
        world.set_tile(IVec2::new(ix + 1, bottom), tile(14));
        world.set_tile(IVec2::new(ix + 3, bottom), tile(BED));
        let player = IVec2::new(ix + 3, iy + 2);
        let bed = IVec2::new(ix + 3, bottom);
        (world, player, bed)
    }

    #[test]
    fn toggles_door_gate_and_trapdoor_columns() {
        let mut world = WorldTiles::new(8, 8);
        for y in 2..=4 {
            world.set_tile(IVec2::new(1, y), tile(CLOSED_DOOR));
        }
        assert_eq!(
            toggle_door(&mut world, IVec2::new(1, 3)),
            Ok(DoorToggle::Opened)
        );
        for y in 2..=4 {
            assert_eq!(active_at(&world, 1, y), Some(tile(OPEN_DOOR)));
        }
        assert_eq!(
            toggle_door(&mut world, IVec2::new(1, 2)),
            Ok(DoorToggle::Closed)
        );
        for y in 2..=4 {
            assert_eq!(active_at(&world, 1, y), Some(tile(CLOSED_DOOR)));
        }

        for y in 1..=5 {
            world.set_tile(IVec2::new(3, y), tile(TALL_GATE_CLOSED));
        }
        assert_eq!(
            toggle_door(&mut world, IVec2::new(3, 5)),
            Ok(DoorToggle::Opened)
        );
        for y in 1..=5 {
            assert_eq!(active_at(&world, 3, y), Some(tile(TALL_GATE_OPEN)));
        }
        assert_eq!(
            toggle_door(&mut world, IVec2::new(3, 1)),
            Ok(DoorToggle::Closed)
        );

        for y in 3..=4 {
            world.set_tile(IVec2::new(5, y), tile(TRAP_DOOR_CLOSED));
        }
        assert_eq!(
            toggle_door(&mut world, IVec2::new(5, 4)),
            Ok(DoorToggle::Opened)
        );
        for y in 3..=4 {
            assert_eq!(active_at(&world, 5, y), Some(tile(TRAP_DOOR_OPEN)));
        }

        assert_eq!(
            toggle_door(&mut world, IVec2::new(7, 7)),
            Err(FurnitureError::NotDoor)
        );
        assert_eq!(
            toggle_door(&mut world, IVec2::new(20, 20)),
            Err(FurnitureError::OutOfBounds)
        );
    }

    #[test]
    fn auto_door_opens_when_player_near_and_closes_when_far() {
        let mut world = WorldTiles::new(14, 10);
        for y in 3..=5 {
            world.set_tile(IVec2::new(5, y), tile(CLOSED_DOOR));
        }
        assert_eq!(
            auto_door_check(&mut world, IVec2::new(5, 4), IVec2::new(7, 4)),
            Ok(DoorToggle::Opened)
        );
        for y in 3..=5 {
            assert_eq!(active_at(&world, 5, y), Some(tile(OPEN_DOOR)));
        }
        assert_eq!(
            auto_door_check(&mut world, IVec2::new(5, 4), IVec2::new(7, 4)),
            Ok(DoorToggle::Unchanged)
        );
        assert_eq!(
            auto_door_check(&mut world, IVec2::new(5, 4), IVec2::new(12, 9)),
            Ok(DoorToggle::Closed)
        );
        for y in 3..=5 {
            assert_eq!(active_at(&world, 5, y), Some(tile(CLOSED_DOOR)));
        }
        assert_eq!(
            auto_door_check(&mut world, IVec2::new(5, 4), IVec2::new(12, 9)),
            Ok(DoorToggle::Unchanged)
        );
    }

    #[test]
    fn bed_sets_spawn_and_sleep_multiplier_blocks_on_hazards() {
        let (world, player, bed) = room_with_bed();
        let mut state = BedState::new();
        let interaction = interact_bed(&world, player, bed, &mut state).unwrap();
        assert_eq!(interaction.spawn_point, player);
        assert_eq!(interaction.housing.interior_tiles, 36);
        assert_eq!(state.spawn_point, Some(player));
        assert!(state.sleeping);

        let safe = WorldHazards::default();
        assert_eq!(sleep_time_multiplier(&state, &safe), 5.0);

        let blocked = [
            WorldHazards {
                blood_moon: true,
                ..WorldHazards::default()
            },
            WorldHazards {
                solar_eclipse: true,
                ..WorldHazards::default()
            },
            WorldHazards {
                boss_active: true,
                ..WorldHazards::default()
            },
            WorldHazards {
                invasion_active: true,
                ..WorldHazards::default()
            },
        ];
        for hazards in blocked {
            assert_eq!(sleep_time_multiplier(&state, &hazards), 1.0);
        }

        let mut events = WorldEvents::new();
        events.blood_moon = true;
        let from_events = WorldHazards::from_events(&events, false);
        assert!(from_events.blocks_sleep());
        assert_eq!(sleep_time_multiplier(&state, &from_events), 1.0);

        let ended = interact_bed(&world, player, bed, &mut state).unwrap();
        assert!(!ended.sleeping);
        assert_eq!(sleep_time_multiplier(&state, &safe), 1.0);
    }

    #[test]
    fn bed_rejects_invalid_housing_and_non_bed_tiles() {
        let (mut world, player, bed) = room_with_bed();
        let mut state = BedState::new();
        world.clear_tile(IVec2::new(3, 3));
        assert_eq!(
            interact_bed(&world, player, bed, &mut state),
            Err(FurnitureError::InvalidHousing(
                HousingError::MissingLightSource
            ))
        );
        assert_eq!(state, BedState::new());

        world.set_tile(IVec2::new(3, 3), tile(4));
        assert_eq!(
            interact_bed(&world, player, IVec2::new(3, 3), &mut state),
            Err(FurnitureError::NotBed)
        );
        assert!(state.spawn_point.is_none());
        assert!(!state.sleeping);
    }

    #[test]
    fn area_buff_scan_collects_all_stations_and_bonuses() {
        let mut world = WorldTiles::new(140, 100);
        let player = IVec2::new(70, 50);
        world.set_tile(IVec2::new(80, 50), tile(CAMPFIRE));
        world.set_tile(IVec2::new(75, 52), tile(CAMPFIRE));
        world.set_tile(IVec2::new(65, 45), tile(BAST_STATUE));
        world.set_tile(IVec2::new(72, 70), tile(SUNFLOWER));
        world.set_tile(IVec2::new(76, 46), tile(GARDEN_GNOME));
        world.set_tile(IVec2::new(68, 49), tile(PEACE_CANDLE));
        world.set_tile(IVec2::new(69, 51), tile(WATER_CANDLE));

        let scan = scan_area_buffs(&world, player);
        assert!(scan.campfire);
        assert!(scan.sunflower);
        assert!(scan.peace_candle);
        assert!(scan.water_candle);
        assert!(scan.bast_statue);
        assert!(scan.garden_gnome);
        assert_eq!(
            scan.buffs,
            vec![
                buff(BUFF_COZY_FIRE),
                buff(BUFF_HAPPY),
                buff(BUFF_PEACE_CANDLE),
                buff(BUFF_WATER_CANDLE),
                buff(BUFF_BAST_DEFENSE),
            ]
        );
        assert_eq!(scan.defense_bonus, 5);
        assert!((scan.luck_bonus - 0.2f32).abs() < f32::EPSILON);
        assert!(scan.has_buff(buff(BUFF_BAST_DEFENSE)));
        assert!(!scan.has_buff(buff(BUFF_CLAIRVOYANCE)));
    }

    #[test]
    fn area_buff_scan_ignores_tiles_outside_vanilla_range() {
        let mut world = WorldTiles::new(200, 100);
        let player = IVec2::new(100, 50);
        world.set_tile(
            IVec2::new(player.x + AREA_BUFF_RADIUS_X + 1, player.y),
            tile(CAMPFIRE),
        );
        world.set_tile(
            IVec2::new(player.x, player.y + AREA_BUFF_RADIUS_Y + 1),
            tile(BAST_STATUE),
        );
        let scan = scan_area_buffs(&world, player);
        assert!(!scan.campfire);
        assert!(!scan.bast_statue);
        assert!(scan.buffs.is_empty());
        assert_eq!(scan.defense_bonus, 0);
        assert_eq!(scan.luck_bonus, 0.0);
    }

    #[test]
    fn clickable_stations_grant_expected_buffs_and_durations() {
        let mut world = WorldTiles::new(4, 4);
        let pos = IVec2::new(1, 1);
        let cases = [
            (
                SHARPENING_STATION,
                BUFF_SHARPENED,
                BuffDuration::UntilDeathOrOverwrite,
            ),
            (AMMO_BOX, BUFF_AMMO_BOX, BuffDuration::UntilDeathOrOverwrite),
            (
                CRYSTAL_BALL,
                BUFF_CLAIRVOYANCE,
                BuffDuration::UntilDeathOrOverwrite,
            ),
            (
                BEWITCHING_TABLE,
                BUFF_BEWITCHED,
                BuffDuration::UntilDeathOrOverwrite,
            ),
            (
                WAR_TABLE,
                BUFF_WAR_TABLE,
                BuffDuration::UntilDeathOrOverwrite,
            ),
            (
                SLICE_OF_CAKE,
                BUFF_SUGAR_RUSH,
                BuffDuration::Ticks(SUGAR_RUSH_DURATION_TICKS),
            ),
        ];
        let mut active = Vec::new();
        let case_count = cases.len();
        for (tile_raw, expected_buff, expected_duration) in cases {
            world.set_tile(pos, tile(tile_raw));
            assert_eq!(
                interact_buff_station(&world, pos, &mut active),
                Ok(buff(expected_buff))
            );
            assert!(active.contains(&buff(expected_buff)));
            assert_eq!(
                station_buff_duration(tile(tile_raw)),
                Some(expected_duration)
            );
        }
        assert_eq!(active.len(), case_count);
        assert_eq!(SUGAR_RUSH_DURATION_TICKS, 7_200);

        world.set_tile(pos, tile(SLICE_OF_CAKE));
        let before = active.len();
        assert_eq!(
            interact_buff_station(&world, pos, &mut active),
            Ok(buff(BUFF_SUGAR_RUSH))
        );
        assert_eq!(active.len(), before);
        assert_eq!(
            active
                .iter()
                .filter(|entry| **entry == buff(BUFF_SUGAR_RUSH))
                .count(),
            1
        );

        world.set_tile(pos, tile(1));
        assert_eq!(
            interact_buff_station(&world, pos, &mut active),
            Err(FurnitureError::NotBuffStation)
        );
    }

    fn pylon_fixture() -> (PylonNetwork, IVec2, IVec2, IVec2) {
        let mut world = WorldTiles::new(30, 30);
        let forest = IVec2::new(4, 4);
        let ocean = IVec2::new(24, 24);
        let universal = IVec2::new(10, 10);
        for pos in [forest, ocean, universal] {
            world.set_tile(pos, tile(PYLON_TILE));
        }
        let mut network = PylonNetwork::new();
        network.register(&world, PylonKind::Forest, forest).unwrap();
        network.register(&world, PylonKind::Ocean, ocean).unwrap();
        network
            .register(&world, PylonKind::Universal, universal)
            .unwrap();
        (network, forest, ocean, universal)
    }

    #[test]
    fn pylon_network_enforces_single_kind_and_tile_placement() {
        let mut world = WorldTiles::new(8, 8);
        let mut network = PylonNetwork::new();
        assert!(network.is_empty());
        let pos = IVec2::new(2, 2);
        assert_eq!(
            network.register(&world, PylonKind::Forest, pos),
            Err(FurnitureError::NotPylon)
        );
        world.set_tile(pos, tile(PYLON_TILE));
        assert_eq!(network.register(&world, PylonKind::Forest, pos), Ok(()));
        assert_eq!(network.len(), 1);
        assert_eq!(
            network.get(PylonKind::Forest),
            Some(PylonRecord::new(PylonKind::Forest, pos))
        );
        let other = IVec2::new(3, 3);
        world.set_tile(other, tile(PYLON_TILE));
        assert_eq!(
            network.register(&world, PylonKind::Forest, other),
            Err(FurnitureError::DuplicatePylon(PylonKind::Forest))
        );
        assert_eq!(
            network.remove(PylonKind::Forest),
            Some(PylonRecord::new(PylonKind::Forest, pos))
        );
        assert!(network.is_empty());
    }

    #[test]
    fn pylon_teleport_validates_npcs_biome_and_hazards() {
        let (network, forest, ocean, universal) = pylon_fixture();
        let npcs = vec![
            IVec2::new(ocean.x - 1, ocean.y),
            IVec2::new(ocean.x + 1, ocean.y - 1),
        ];
        let base = PylonTeleportContext::new(
            IVec2::new(forest.x + 1, forest.y),
            PylonKind::Forest,
            PylonKind::Ocean,
            &npcs,
            WorldHazards::default(),
        );
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &base),
            Ok(ocean)
        );

        let one = [npcs[0]];
        let mut context = base;
        context.town_npc_tiles = &one;
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::InsufficientTownNpcs(1))
        );

        context.town_npc_tiles = &[];
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::InsufficientTownNpcs(0))
        );

        let mut context = base;
        context.hazards.boss_active = true;
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::BossActive)
        );

        let mut context = base;
        context.hazards.invasion_active = true;
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::InvasionActive)
        );

        let context = PylonTeleportContext::new(
            base.player_tile,
            PylonKind::Forest,
            PylonKind::Jungle,
            &[],
            WorldHazards::default(),
        );
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Universal, &context),
            Ok(universal)
        );

        let mut context = base;
        context.destination_biome = PylonKind::Forest;
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::DestinationBiomeMismatch)
        );

        let mut context = base;
        context.source_biome = PylonKind::Ocean;
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::SourceBiomeMismatch)
        );

        let mut context = base;
        context.player_tile = IVec2::new(forest.x + PYLON_INTERACTION_RANGE + 1, forest.y);
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Ocean, &context),
            Err(FurnitureError::PlayerTooFarFromPylon)
        );

        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Desert, &base),
            Err(FurnitureError::DestinationPylonMissing(PylonKind::Desert))
        );
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Desert, PylonKind::Ocean, &base),
            Err(FurnitureError::SourcePylonMissing(PylonKind::Desert))
        );
        assert_eq!(
            try_teleport_pylon(&network, PylonKind::Forest, PylonKind::Forest, &base),
            Err(FurnitureError::SamePylon)
        );

        assert_eq!(count_nearby_town_npcs(ocean, &npcs), 2);
        let far = [IVec2::new(ocean.x + PYLON_NPC_RADIUS_X + 1, ocean.y)];
        assert_eq!(count_nearby_town_npcs(ocean, &far), 0);
    }

    #[test]
    fn personal_storage_banks_are_separate_40_slots() {
        let storage = PersonalStorage::default();
        assert_eq!(PERSONAL_STORAGE_SLOTS, 40);
        for kind in VaultKind::ALL {
            assert_eq!(storage.bank(kind).len(), 40);
            assert!(storage.bank(kind).iter().all(|slot| slot.is_none()));
        }
    }

    #[test]
    fn personal_storage_deposit_withdraw_and_quick_stack() {
        let mut storage = PersonalStorage::default();
        let mut stack = item(1, 150, 99);
        assert_eq!(storage.deposit(VaultKind::PiggyBank, &mut stack), 150);
        assert!(stack.is_empty());
        assert_eq!(storage.piggy_bank[0].unwrap().stack, 99);
        assert_eq!(storage.piggy_bank[1].unwrap().stack, 51);

        assert!(storage.safe[0].is_none());
        let mut safe_stack = item(1, 20, 99);
        assert_eq!(storage.deposit(VaultKind::Safe, &mut safe_stack), 20);
        assert_eq!(storage.safe[0].unwrap().stack, 20);
        assert_eq!(storage.piggy_bank[0].unwrap().stack, 99);

        let mut extra = item(1, 70, 99);
        assert_eq!(storage.deposit(VaultKind::PiggyBank, &mut extra), 70);
        assert_eq!(storage.piggy_bank[0].unwrap().stack, 99);
        assert_eq!(storage.piggy_bank[1].unwrap().stack, 99);
        assert_eq!(storage.piggy_bank[2].unwrap().stack, 22);

        let withdrawn = storage.withdraw(VaultKind::PiggyBank, 0, 10).unwrap();
        assert_eq!(withdrawn.stack, 10);
        assert_eq!(withdrawn.item_id, ItemId::new(1).unwrap());
        assert_eq!(storage.piggy_bank[0].unwrap().stack, 89);

        let rest = storage.withdraw(VaultKind::PiggyBank, 2, 999).unwrap();
        assert_eq!(rest.stack, 22);
        assert!(storage.piggy_bank[2].is_none());
        assert!(storage.withdraw(VaultKind::PiggyBank, 2, 1).is_none());
        assert!(storage.withdraw(VaultKind::PiggyBank, 40, 1).is_none());
        assert!(storage.withdraw(VaultKind::PiggyBank, 0, 0).is_none());

        let mut quick_bank = PersonalStorage::default();
        quick_bank.defenders_forge[0] = Some(item(5, 40, 99));
        let mut quick = item(5, 80, 99);
        assert_eq!(
            quick_bank.quick_stack(VaultKind::DefendersForge, &mut quick),
            59
        );
        assert_eq!(quick.stack, 21);
        assert_eq!(quick_bank.defenders_forge[0].unwrap().stack, 99);
        assert!(quick_bank.defenders_forge[1].is_none());

        let mut unmatched = item(6, 10, 99);
        assert_eq!(
            quick_bank.quick_stack(VaultKind::DefendersForge, &mut unmatched),
            0
        );
        assert_eq!(unmatched.stack, 10);
        assert_eq!(
            quick_bank.deposit(VaultKind::DefendersForge, &mut unmatched),
            10
        );
        assert_eq!(quick_bank.defenders_forge[1].unwrap().stack, 10);

        let whole = storage.withdraw_stack(VaultKind::PiggyBank, 0).unwrap();
        assert_eq!(whole.stack, 89);
        assert!(storage.piggy_bank[0].is_none());
    }

    #[test]
    fn void_vault_auto_pickup_handles_overflow() {
        let mut storage = PersonalStorage::default();
        let mut stack = item(9, 150, 100);
        assert_eq!(storage.void_vault_auto_pickup(&mut stack), 150);
        assert!(stack.is_empty());
        assert_eq!(storage.void_vault[0].unwrap().stack, 100);
        assert_eq!(storage.void_vault[1].unwrap().stack, 50);
        assert!(storage.piggy_bank[0].is_none());

        for slot in storage.void_vault.iter_mut().skip(2) {
            *slot = Some(item(3, 100, 100));
        }
        let mut overflow = item(4, 25, 100);
        assert_eq!(storage.void_vault_auto_pickup(&mut overflow), 0);
        assert_eq!(overflow.stack, 25);

        storage.void_vault[5] = None;
        let mut partial = item(4, 150, 100);
        assert_eq!(storage.void_vault_auto_pickup(&mut partial), 100);
        assert_eq!(partial.stack, 50);
        assert_eq!(storage.void_vault[5].unwrap().stack, 100);
    }
}
