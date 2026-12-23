//! Expand release 329 column runs for simulation. The source world remains
//! the template for writing back entities, unknown fields and run encodings.

use std::io::{Error, ErrorKind, Result};
use tr_core::{IVec2, TILE_COUNT};
use tr_format::world::{Liquid, TileIds, TileRun, World, WorldHeader};
use tr_sim::tiles::{LiquidKind, Slope, TileCell, WorldTiles, coating};

// The simulation's low four bits describe foreground coatings.
pub const WALL_ILLUMINANT: u8 = 1 << 4;
pub const WALL_INVISIBLE: u8 = 1 << 5;

// Save shapes describe the sloping edge. Simulation names the solid corner.
const SHAPES: [Slope; 6] = [
    Slope::Full,
    Slope::HalfBrick,
    Slope::BottomLeft,
    Slope::BottomRight,
    Slope::TopLeft,
    Slope::TopRight,
];

pub struct WorldSnapshot {
    pub header: WorldHeader,
    pub tiles: WorldTiles,
}

fn validate(world: &World) -> Result<()> {
    let h = &world.header;
    if !(1..=8400).contains(&h.width)
        || !(1..=2400).contains(&h.height)
        || world.columns.len() != h.width as usize
        || world
            .columns
            .iter()
            .any(|col| col.iter().map(|r| u64::from(r.repeats) + 1).sum::<u64>() != h.height as u64)
    {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "world dimensions and tile runs disagree",
        ));
    }
    Ok(())
}

impl WorldSnapshot {
    pub fn from_world(world: &World) -> Result<Self> {
        validate(world)?;
        let header = world.header.clone();
        let mut tiles = WorldTiles::new(header.width as usize, header.height as usize);
        for (x, column) in world.columns.iter().enumerate() {
            let mut y = 0;
            for run in column {
                let end = y + i32::from(run.repeats) + 1;
                let cell = expand(run);
                if cell != TileCell::empty() {
                    for row in y..end {
                        *tiles.get_mut(IVec2::new(x as i32, row)).unwrap() = cell;
                    }
                }
                y = end;
            }
            // Bound the dirty-position scratch list on large worlds.
            if x % 64 == 63 {
                tiles.clear_dirty();
            }
        }
        tiles.clear_dirty();
        Ok(Self { header, tiles })
    }

    /// Update the original save, splitting runs at edited cells. Never merge
    /// across original boundaries, which can carry distinct encoding hints.
    pub fn write_back(&self, world: &mut World) -> Result<()> {
        validate(world)?;
        if self.tiles.width() != world.header.width as usize
            || self.tiles.height() != world.header.height as usize
            || self.header.width != world.header.width
            || self.header.height != world.header.height
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "cannot resize world during write-back",
            ));
        }
        for (x, column) in world.columns.iter_mut().enumerate() {
            let mut updated = Vec::with_capacity(column.len());
            let mut y = 0;
            for original in column.iter() {
                let mut previous = None;
                for _ in 0..=original.repeats {
                    let cell = self.tiles.get(IVec2::new(x as i32, y)).unwrap();
                    y += 1;
                    if previous == Some(cell) {
                        let last: &mut TileRun = updated.last_mut().unwrap();
                        last.repeats += 1;
                    } else {
                        updated.push(pack(cell, original, &world.frame_important));
                        previous = Some(cell);
                    }
                }
            }
            *column = updated;
        }
        world.header.clone_from(&self.header);
        world.footer.name.clone_from(&self.header.name);
        world.footer.id = self.header.id;
        Ok(())
    }
}

fn expand(run: &TileRun) -> TileCell {
    let (liquid_kind, liquid_amount) =
        run.liquid.map_or((LiquidKind::None, 0), |(kind, amount)| {
            (
                match kind {
                    Liquid::Water => LiquidKind::Water,
                    Liquid::Lava => LiquidKind::Lava,
                    Liquid::Honey => LiquidKind::Honey,
                    Liquid::Shimmer => LiquidKind::Shimmer,
                },
                amount,
            )
        });
    // Unframed terrain is resolved from its neighborhood only when visible.
    let [frame_x, frame_y] = run.frame.unwrap_or(if run.ids.tile.is_some() {
        [-1, -1]
    } else {
        [0, 0]
    });
    TileCell {
        active: run.ids.tile,
        wall: run.ids.wall,
        frame_x,
        frame_y,
        liquid_kind,
        liquid_amount,
        slope: SHAPES.get(run.shape as usize).copied().unwrap_or_default(),
        actuated: run.inactive,
        actuator: run.actuator,
        wires: run.wires,
        tile_paint: run.tile_paint.unwrap_or_default(),
        wall_paint: run.wall_paint.unwrap_or_default(),
        coatings: (u8::from(run.fullbright_tile) * coating::ILLUMINANT)
            | (u8::from(run.invisible_tile) * coating::INVISIBLE)
            | (u8::from(run.fullbright_wall) * WALL_ILLUMINANT)
            | (u8::from(run.invisible_wall) * WALL_INVISIBLE),
    }
}

fn pack(cell: &TileCell, original: &TileRun, important: &[bool; TILE_COUNT]) -> TileRun {
    let kind = match cell.liquid_kind {
        LiquidKind::Water => Some(Liquid::Water),
        LiquidKind::Lava => Some(Liquid::Lava),
        LiquidKind::Honey => Some(Liquid::Honey),
        LiquidKind::Shimmer => Some(Liquid::Shimmer),
        LiquidKind::None => None,
    };
    let shape = if cell.slope.is_full() && original.shape >= 6 {
        original.shape
    } else {
        SHAPES.iter().position(|s| *s == cell.slope).unwrap() as u8
    };
    let paint = |value, old| (value != 0 || old == Some(0)).then_some(value);
    TileRun {
        repeats: 0,
        ids: TileIds {
            tile: cell.active,
            wall: cell.wall,
        },
        frame: cell
            .active
            .filter(|id| important[id.index()])
            .map(|_| [cell.frame_x, cell.frame_y]),
        tile_paint: cell
            .active
            .and_then(|_| paint(cell.tile_paint, original.tile_paint)),
        wall_paint: cell
            .wall
            .and_then(|_| paint(cell.wall_paint, original.wall_paint)),
        liquid: kind.map(|k| (k, cell.liquid_amount)),
        wires: cell.wires,
        shape,
        inactive: cell.actuated,
        actuator: cell.actuator,
        fullbright_tile: cell.has_coating(coating::ILLUMINANT),
        fullbright_wall: cell.has_coating(WALL_ILLUMINANT),
        invisible_tile: cell.has_coating(coating::INVISIBLE),
        invisible_wall: cell.has_coating(WALL_INVISIBLE),
        encoding: original.encoding,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{TileId, WallId};
    use tr_format::world::{Footer, SECTIONS};

    fn fixture() -> World {
        let mut important = [false; TILE_COUNT];
        important[4] = true;
        let run = TileRun {
            ids: TileIds {
                tile: Some(TileId::new(4).unwrap()),
                wall: Some(WallId::new(300).unwrap()),
            },
            repeats: 2,
            frame: Some([18, 36]),
            shape: 2,
            wires: [true, false, true, true],
            tile_paint: Some(0),
            wall_paint: Some(16),
            actuator: true,
            inactive: true,
            invisible_wall: true,
            fullbright_tile: true,
            liquid: Some((Liquid::Shimmer, 199)),
            encoding: [0, 128, 0, 32],
            ..Default::default()
        };
        World {
            metadata: Default::default(),
            offsets: [0; SECTIONS.len()],
            frame_important: important,
            frame_padding: 0,
            header: WorldHeader {
                name: "Sample".into(),
                width: 2,
                height: 3,
                spawn: [1, 2],
                surface: 1.5,
                rock_layer: 2.,
                daytime: true,
                time: 1200.,
                ..Default::default()
            },
            columns: vec![
                vec![run],
                vec![TileRun {
                    repeats: 2,
                    ..Default::default()
                }],
            ],
            chests: vec![],
            signs: vec![],
            npcs: Default::default(),
            entities: vec![],
            plates: vec![],
            rooms: vec![],
            bestiary: Default::default(),
            powers: vec![],
            footer: Footer {
                valid: true,
                name: "Sample".into(),
                id: 0,
            },
        }
    }

    #[test]
    fn round_trip_columns_and_split_an_edited_run() {
        let bytes = fixture().encode().unwrap();
        let mut world = World::decode(&bytes).unwrap();
        let mut snapshot = WorldSnapshot::from_world(&world).unwrap();
        assert_eq!(snapshot.header, world.header);
        assert!(!snapshot.tiles.has_dirty());
        let cell = snapshot.tiles.get(IVec2::new(0, 2)).unwrap();
        assert_eq!(cell.slope, Slope::BottomLeft);
        assert_eq!(cell.coatings, coating::ILLUMINANT | WALL_INVISIBLE);
        assert_eq!(cell.liquid_amount, 199);
        assert_eq!(
            snapshot.tiles.get(IVec2::new(1, 0)),
            Some(&TileCell::empty())
        );
        snapshot.write_back(&mut world).unwrap();
        assert_eq!(world.encode().unwrap(), bytes);
        snapshot.header.name = "Edited".into();
        snapshot.tiles.get_mut(IVec2::new(0, 1)).unwrap().frame_y = 54;
        snapshot.write_back(&mut world).unwrap();
        let edited = World::decode(&world.encode().unwrap()).unwrap();
        assert_eq!(edited.footer.name, "Edited");
        assert_eq!(edited.columns[0].len(), 3);
        assert_eq!(edited.columns[0][1].frame, Some([18, 54]));
        assert_eq!(edited.columns[0][0], edited.columns[0][2]);
    }

    #[test]
    fn reject_run_overflow() {
        let mut world = fixture();
        world.columns[1][0].repeats = 3;
        assert!(WorldSnapshot::from_world(&world).is_err());
    }
}
