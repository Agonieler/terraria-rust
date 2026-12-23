//! Column-major tile runs. Retaining run boundaries and width hints lets an
//! edit leave even unnecessarily wide encodings elsewhere in the map intact.
use super::TileIds;
use crate::binary::{Wire, invalid};
use std::io::Result;
use tr_core::{TILE_COUNT, TileId, WallId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liquid {
    Water,
    Lava,
    Honey,
    Shimmer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileRun {
    /// Number of additional tiles below this one, never across a column.
    pub repeats: u16,
    pub ids: TileIds,
    pub frame: Option<[i16; 2]>,
    pub tile_paint: Option<u8>,
    pub wall_paint: Option<u8>,
    pub liquid: Option<(Liquid, u8)>,
    /// Red, blue, green, yellow.
    pub wires: [bool; 4],
    /// 0 solid, 1 half-brick, 2 through 5 slopes.
    pub shape: u8,
    pub actuator: bool,
    pub inactive: bool,
    pub invisible_tile: bool,
    pub invisible_wall: bool,
    pub fullbright_tile: bool,
    pub fullbright_wall: bool,
    /// Original header bytes for reserved bits, extended headers and widths.
    /// Use zeros for new records.
    pub encoding: [u8; 4],
}

impl TileRun {
    fn read(input: &mut &[u8], important: &[bool; TILE_COUNT]) -> Result<Self> {
        let mut encoding = [0; 4];
        for byte in &mut encoding {
            *byte = u8::read(input)?;
            if *byte & 1 == 0 {
                break;
            }
        }
        let [a, b, c, d] = encoding;
        let mut run = Self {
            encoding,
            wires: [b & 2 != 0, b & 4 != 0, b & 8 != 0, c & 32 != 0],
            shape: (b >> 4) & 7,
            actuator: c & 2 != 0,
            inactive: c & 4 != 0,
            invisible_tile: d & 2 != 0,
            invisible_wall: d & 4 != 0,
            fullbright_tile: d & 8 != 0,
            fullbright_wall: d & 16 != 0,
            ..Self::default()
        };
        if a & 2 != 0 {
            let id = if a & 32 != 0 {
                u16::read(input)?
            } else {
                u8::read(input)? as u16
            };
            let tile = TileId::new(id).map_err(|_| invalid("invalid tile ID"))?;
            run.ids.tile = Some(tile);
            if important[tile.index()] {
                run.frame = Some(Wire::read(input)?);
            }
            if c & 8 != 0 {
                run.tile_paint = Some(u8::read(input)?);
            }
        }
        let mut wall = 0;
        if a & 4 != 0 {
            wall = u8::read(input)? as u16;
            if c & 16 != 0 {
                run.wall_paint = Some(u8::read(input)?);
            }
        }
        if a & 24 != 0 {
            let kind = match (a & 24, c & 128 != 0) {
                (_, true) => Liquid::Shimmer,
                (8, _) => Liquid::Water,
                (16, _) => Liquid::Lava,
                _ => Liquid::Honey,
            };
            run.liquid = Some((kind, u8::read(input)?));
        }
        // The high wall byte follows the liquid, not the low wall byte.
        if c & 64 != 0 {
            wall |= (u8::read(input)? as u16) << 8;
        }
        if a & 4 != 0 {
            run.ids.wall = Some(WallId::new(wall).map_err(|_| invalid("invalid wall ID"))?);
        } else if c & 64 != 0 {
            return Err(invalid("extended wall without wall"));
        }
        run.repeats = match a >> 6 {
            0 => 0,
            1 => u8::read(input)? as u16,
            _ => u16::read(input)?,
        };
        Ok(run)
    }

    fn write(&self, out: &mut Vec<u8>, important: &[bool; TILE_COUNT]) -> Result<()> {
        let tile = self.ids.tile;
        let wall = self.ids.wall;
        if self.frame.is_some() != tile.is_some_and(|t| important[t.index()])
            || (tile.is_none() && self.tile_paint.is_some())
            || (wall.is_none() && self.wall_paint.is_some())
            || self.shape > 7
        {
            return Err(invalid("inconsistent tile frame, paint or shape"));
        }
        let [old_a, old_b, old_c, old_d] = self.encoding;
        let width = (old_a >> 6).max(if self.repeats > 255 {
            2
        } else {
            u8::from(self.repeats > 0)
        });
        let mut a = width << 6;
        if let Some(id) = tile {
            a |= 2;
            if id.get() > 255 || old_a & 32 != 0 {
                a |= 32;
            }
        }
        let [red, blue, green, yellow] = self.wires;
        let mut b = (old_b & 128)
            | self.shape << 4
            | (red as u8) << 1
            | (blue as u8) << 2
            | (green as u8) << 3;
        let mut c = (self.actuator as u8) << 1
            | (self.inactive as u8) << 2
            | (self.tile_paint.is_some() as u8) << 3
            | (self.wall_paint.is_some() as u8) << 4
            | (yellow as u8) << 5;
        if let Some(id) = wall {
            a |= 4;
            if id.get() > 255 || old_c & 64 != 0 {
                c |= 64;
            }
        }
        if let Some((kind, _)) = self.liquid {
            a |= match kind {
                Liquid::Water => 8,
                Liquid::Lava => 16,
                Liquid::Honey => 24,
                Liquid::Shimmer => {
                    c |= 128;
                    (old_a & 24).max(8)
                }
            };
        }
        let d = (old_d & 0xe1)
            | (self.invisible_tile as u8) << 1
            | (self.invisible_wall as u8) << 2
            | (self.fullbright_tile as u8) << 3
            | (self.fullbright_wall as u8) << 4;
        if d != 0 || old_c & 1 != 0 {
            c |= 1;
        }
        if c != 0 || old_b & 1 != 0 {
            b |= 1;
        }
        if b != 0 || old_a & 1 != 0 {
            a |= 1;
        }
        for byte in [a, b, c, d] {
            out.push(byte);
            if byte & 1 == 0 {
                break;
            }
        }
        if let Some(id) = tile {
            if a & 32 != 0 {
                id.get().write(out)?;
            } else {
                out.push(id.get() as u8);
            }
            if let Some(frame) = self.frame {
                frame.write(out)?;
            }
            if let Some(paint) = self.tile_paint {
                out.push(paint);
            }
        }
        if let Some(id) = wall {
            out.push(id.get() as u8);
            if let Some(paint) = self.wall_paint {
                out.push(paint);
            }
        }
        if let Some((_, amount)) = self.liquid {
            out.push(amount);
        }
        if let Some(id) = wall.filter(|_| c & 64 != 0) {
            out.push((id.get() >> 8) as u8);
        }
        match width {
            0 => {}
            1 => out.push(self.repeats as u8),
            _ => self.repeats.write(out)?,
        }
        Ok(())
    }
}

pub(super) fn read_columns(
    input: &mut &[u8],
    width: usize,
    height: usize,
    important: &[bool; TILE_COUNT],
) -> Result<Vec<Vec<TileRun>>> {
    let mut columns = Vec::new();
    for _ in 0..width {
        let mut remaining = height;
        let mut column = Vec::new();
        while remaining > 0 {
            let run = TileRun::read(input, important)?;
            remaining = remaining
                .checked_sub(1 + usize::from(run.repeats))
                .ok_or_else(|| invalid("tile run crosses column"))?;
            column.push(run);
        }
        columns.push(column);
    }
    Ok(columns)
}

pub(super) fn write_columns(
    columns: &[Vec<TileRun>],
    out: &mut Vec<u8>,
    width: usize,
    height: usize,
    important: &[bool; TILE_COUNT],
) -> Result<()> {
    if columns.len() != width {
        return Err(invalid("wrong number of columns"));
    }
    for column in columns {
        let mut remaining = height;
        for run in column {
            remaining = remaining
                .checked_sub(1 + usize::from(run.repeats))
                .ok_or_else(|| invalid("tile run crosses column"))?;
            run.write(out, important)?;
        }
        if remaining != 0 {
            return Err(invalid("incomplete column"));
        }
    }
    Ok(())
}
