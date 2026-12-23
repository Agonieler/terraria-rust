//! Ordered records in the sections following the tile grid.
use crate::binary::{Wire, invalid};
use std::io::Result;

record!(Chest {
    x: i32,
    y: i32,
    name: String,
    /// Release 329 stores a separate slot count on each chest.
    slots: Vec<ChestSlot>,
});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChestSlot {
    pub stack: i16,
    pub item_id: i32,
    pub prefix: u8,
}
impl Wire for ChestSlot {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let stack = i16::read(input)?;
        if stack == 0 {
            return Ok(Self::default());
        }
        Ok(Self {
            stack,
            item_id: i32::read(input)?,
            prefix: u8::read(input)?,
        })
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        self.stack.write(out)?;
        if self.stack != 0 {
            self.item_id.write(out)?;
            self.prefix.write(out)?;
        } else if self.item_id != 0 || self.prefix != 0 {
            return Err(invalid("empty slot cannot store an item"));
        }
        Ok(())
    }
}

record!(Sign {
    text: String,
    x: i32,
    y: i32
});

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Npcs {
    pub shimmered: Vec<i32>,
    pub town: Vec<TownNpc>,
    pub pillars: Vec<Pillar>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownNpc {
    pub id: i32,
    pub name: String,
    pub position: [f32; 2],
    pub homeless: bool,
    pub home: [i32; 2],
    pub variation: Option<i32>,
    pub reserved_flags: u8,
    pub homeless_despawn: bool,
}
record!(Pillar {
    id: i32,
    position: [f32; 2]
});

impl Wire for TownNpc {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let id = i32::read(input)?;
        let name = String::read(input)?;
        let position = Wire::read(input)?;
        let homeless = bool::read(input)?;
        let home = Wire::read(input)?;
        let flags = u8::read(input)?;
        let variation = if flags & 1 != 0 {
            Some(i32::read(input)?)
        } else {
            None
        };
        Ok(Self {
            id,
            name,
            position,
            homeless,
            home,
            variation,
            reserved_flags: flags & !1,
            homeless_despawn: bool::read(input)?,
        })
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        self.id.write(out)?;
        self.name.write(out)?;
        self.position.write(out)?;
        self.homeless.write(out)?;
        self.home.write(out)?;
        out.push((self.reserved_flags & !1) | u8::from(self.variation.is_some()));
        if let Some(v) = self.variation {
            v.write(out)?;
        }
        self.homeless_despawn.write(out)
    }
}

pub(super) fn read_terminated<T: Wire>(input: &mut &[u8]) -> Result<Vec<T>> {
    let mut list = Vec::new();
    while bool::read(input)? {
        list.push(T::read(input)?);
    }
    Ok(list)
}
pub(super) fn write_terminated<T: Wire>(list: &[T], out: &mut Vec<u8>) -> Result<()> {
    for value in list {
        out.push(1);
        value.write(out)?;
    }
    out.push(0);
    Ok(())
}

impl Wire for Npcs {
    fn read(input: &mut &[u8]) -> Result<Self> {
        Ok(Self {
            shimmered: Wire::read(input)?,
            town: read_terminated(input)?,
            pillars: read_terminated(input)?,
        })
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        self.shimmered.write(out)?;
        write_terminated(&self.town, out)?;
        write_terminated(&self.pillars, out)
    }
}

record!(Room {
    npc_id: i32,
    x: i32,
    y: i32
});
record!(KillCount {
    key: String,
    count: i32
});
record!(Bestiary {
    kills:Vec<KillCount>,
    seen:Vec<String>,
    chatted:Vec<String>,
});

#[derive(Clone, Debug, PartialEq)]
pub enum CreativePower {
    FreezeTime(bool),
    TimeRate(f32),
    FreezeRain(bool),
    FreezeWind(bool),
    Difficulty(f32),
    StopBiomeSpread(bool),
}
impl Wire for CreativePower {
    fn read(input: &mut &[u8]) -> Result<Self> {
        Ok(match u16::read(input)? {
            0 => Self::FreezeTime(bool::read(input)?),
            8 => Self::TimeRate(f32::read(input)?),
            9 => Self::FreezeRain(bool::read(input)?),
            10 => Self::FreezeWind(bool::read(input)?),
            12 => Self::Difficulty(f32::read(input)?),
            13 => Self::StopBiomeSpread(bool::read(input)?),
            _ => return Err(invalid("unknown creative power")),
        })
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        let id: u16 = match self {
            Self::FreezeTime(_) => 0,
            Self::TimeRate(_) => 8,
            Self::FreezeRain(_) => 9,
            Self::FreezeWind(_) => 10,
            Self::Difficulty(_) => 12,
            Self::StopBiomeSpread(_) => 13,
        };
        id.write(out)?;
        match self {
            Self::TimeRate(v) | Self::Difficulty(v) => v.write(out),
            Self::FreezeTime(v)
            | Self::FreezeRain(v)
            | Self::FreezeWind(v)
            | Self::StopBiomeSpread(v) => v.write(out),
        }
    }
}
record!(Footer {
    valid: bool,
    name: String,
    id: i32
});
