//! Lossless release 329 world records. Only compressed runs are stored.
//! Offsets refer to the input. Encoding always rebuilds the pointer table.
mod entities;
mod header;
mod sections;
mod tiles;

pub use entities::*;
pub use header::WorldHeader;
pub use sections::*;
pub use tiles::{Liquid, TileRun};

use crate::binary::{Metadata, Wire, invalid, read_list, take, write_list};
use std::io::{Error, Result};
use tr_core::TILE_COUNT;

pub const SECTIONS: [&str; 11] = [
    "world header",
    "tiles",
    "chests",
    "signs",
    "NPCs",
    "tile entities",
    "weighted pressure plates",
    "town rooms",
    "bestiary",
    "creative powers",
    "footer",
];
const KIND: u8 = 2;
const FRAME_BYTES: usize = TILE_COUNT.div_ceil(8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileIds {
    pub tile: Option<tr_core::TileId>,
    pub wall: Option<tr_core::WallId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub metadata: Metadata,
    pub offsets: [usize; SECTIONS.len()],
    pub frame_important: [bool; TILE_COUNT],
    pub frame_padding: u8,
    pub header: WorldHeader,
    pub columns: Vec<Vec<TileRun>>,
    pub chests: Vec<Chest>,
    pub signs: Vec<Sign>,
    pub npcs: Npcs,
    pub entities: Vec<TileEntity>,
    pub plates: Vec<[i32; 2]>,
    pub rooms: Vec<Room>,
    pub bestiary: Bestiary,
    pub powers: Vec<CreativePower>,
    pub footer: Footer,
}

fn dimensions(header: &WorldHeader) -> Result<(usize, usize)> {
    if header.width <= 0 || header.height <= 0 || header.width > 8400 || header.height > 2400 {
        return Err(invalid("invalid release 329 world dimensions"));
    }
    Ok((header.width as usize, header.height as usize))
}

struct Sections<'a> {
    bytes: &'a [u8],
    offsets: [usize; SECTIONS.len()],
}
impl Sections<'_> {
    fn parse<T>(&self, index: usize, read: impl FnOnce(&mut &[u8]) -> Result<T>) -> Result<T> {
        let start = self.offsets[index];
        let end = self
            .offsets
            .get(index + 1)
            .copied()
            .unwrap_or(self.bytes.len());
        let mut input = &self.bytes[start..end];
        let value = read(&mut input).and_then(|v| {
            if input.is_empty() {
                Ok(v)
            } else {
                Err(invalid("unconsumed section bytes"))
            }
        });
        value.map_err(|e| {
            Error::new(
                e.kind(),
                format!("{} at byte {}: {e}", SECTIONS[index], end - input.len()),
            )
        })
    }
}

impl World {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut input = bytes;
        let metadata = Metadata::decode(&mut input, KIND)?;
        if i16::read(&mut input)? != SECTIONS.len() as i16 {
            return Err(invalid("wrong section count"));
        }
        let mut offsets = [0; SECTIONS.len()];
        for offset in &mut offsets {
            *offset =
                usize::try_from(i32::read(&mut input)?).map_err(|_| invalid("negative pointer"))?;
        }
        if i16::read(&mut input)? != TILE_COUNT as i16 {
            return Err(invalid("wrong frame bit count"));
        }
        let bits = take(&mut input, FRAME_BYTES)?;
        let frame_important = std::array::from_fn(|i| bits[i / 8] & (1 << (i % 8)) != 0);
        let frame_padding = bits[FRAME_BYTES - 1] & (!0u8 << (TILE_COUNT % 8));
        if offsets[0] != bytes.len() - input.len()
            || offsets.windows(2).any(|w| w[0] >= w[1])
            || offsets[SECTIONS.len() - 1] >= bytes.len()
        {
            return Err(invalid("invalid section offsets"));
        }
        let sections = Sections { bytes, offsets };
        let header = sections.parse(0, WorldHeader::read)?;
        let (width, height) = dimensions(&header)?;
        let columns = sections.parse(1, |input| {
            tiles::read_columns(input, width, height, &frame_important)
        })?;
        let footer = sections.parse(10, Footer::read)?;
        if !footer.valid || footer.name != header.name || footer.id != header.id {
            return Err(invalid("footer does not match world header"));
        }
        Ok(Self {
            metadata,
            offsets,
            frame_important,
            frame_padding,
            header,
            columns,
            chests: sections.parse(2, read_list::<i16, _>)?,
            signs: sections.parse(3, read_list::<i16, _>)?,
            npcs: sections.parse(4, Npcs::read)?,
            entities: sections.parse(5, Vec::read)?,
            plates: sections.parse(6, Vec::read)?,
            rooms: sections.parse(7, Vec::read)?,
            bestiary: sections.parse(8, Bestiary::read)?,
            powers: sections.parse(9, read_terminated)?,
            footer,
        })
    }

    /// Encode in file order. Header edits to the name or ID automatically
    /// update the footer. Original offsets are never used for writing.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let (width, height) = dimensions(&self.header)?;
        let mut out = Vec::new();
        self.metadata.encode(&mut out, KIND)?;
        (SECTIONS.len() as i16).write(&mut out)?;
        let table = out.len();
        out.resize(table + SECTIONS.len() * 4, 0);
        (TILE_COUNT as i16).write(&mut out)?;
        let mut bits = [0u8; FRAME_BYTES];
        bits[FRAME_BYTES - 1] = self.frame_padding & (!0u8 << (TILE_COUNT % 8));
        for (i, &flag) in self.frame_important.iter().enumerate() {
            bits[i / 8] |= (flag as u8) << (i % 8);
        }
        out.extend_from_slice(&bits);
        for index in 0..SECTIONS.len() {
            let offset = i32::try_from(out.len()).map_err(|_| invalid("world too large"))?;
            let pos = table + index * 4;
            out[pos..pos + 4].copy_from_slice(&offset.to_le_bytes());
            match index {
                0 => self.header.write(&mut out)?,
                1 => tiles::write_columns(
                    &self.columns,
                    &mut out,
                    width,
                    height,
                    &self.frame_important,
                )?,
                2 => write_list::<i16, _>(&self.chests, &mut out)?,
                3 => write_list::<i16, _>(&self.signs, &mut out)?,
                4 => self.npcs.write(&mut out)?,
                5 => self.entities.write(&mut out)?,
                6 => self.plates.write(&mut out)?,
                7 => self.rooms.write(&mut out)?,
                8 => self.bestiary.write(&mut out)?,
                9 => write_terminated(&self.powers, &mut out)?,
                10 => {
                    if !self.footer.valid {
                        return Err(invalid("invalid footer"));
                    }
                    true.write(&mut out)?;
                    self.header.name.write(&mut out)?;
                    self.header.id.write(&mut out)?;
                }
                _ => unreachable!(),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
