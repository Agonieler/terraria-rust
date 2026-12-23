//! Unlike chest slots, entity items use a short ID and end with the stack.
use crate::binary::{Wire, invalid};
use std::io::Result;

record!(EntityItem {
    item_id: i16,
    prefix: u8,
    stack: i16
});

#[derive(Clone, Debug, PartialEq)]
pub struct TileEntity {
    pub id: i32,
    pub position: [i16; 2],
    pub data: EntityData,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntityData {
    TrainingDummy(i16),
    ItemFrame(EntityItem),
    LogicSensor {
        check: u8,
        on: bool,
    },
    DisplayDoll {
        equipment: u8,
        dyes: u8,
        pose: u8,
        extra: u8,
        /// Occupied slots in file order. The bottom three bits of extra
        /// contribute one record each in addition to equipment and dyes.
        items: Vec<EntityItem>,
    },
    WeaponRack(EntityItem),
    HatRack {
        mask: u8,
        items: Vec<EntityItem>,
    },
    FoodPlatter(EntityItem),
    Pylon,
    DisplayJar(EntityItem),
    KiteAnchor(i16),
    CritterAnchor(i16),
}

fn slots(equipment: u8, dyes: u8, extra: u8) -> usize {
    (equipment.count_ones() + dyes.count_ones() + (extra & 7).count_ones()) as usize
}
fn read_items(input: &mut &[u8], count: usize) -> Result<Vec<EntityItem>> {
    (0..count).map(|_| EntityItem::read(input)).collect()
}
fn write_items(items: &[EntityItem], out: &mut Vec<u8>, count: usize) -> Result<()> {
    if items.len() != count {
        return Err(invalid("tile entity slot mask mismatch"));
    }
    for item in items {
        item.write(out)?;
    }
    Ok(())
}

impl Wire for TileEntity {
    fn read(input: &mut &[u8]) -> Result<Self> {
        use EntityData::*;
        let kind = u8::read(input)?;
        let id = i32::read(input)?;
        let position = Wire::read(input)?;
        let data = match kind {
            0 => TrainingDummy(i16::read(input)?),
            1 => ItemFrame(Wire::read(input)?),
            2 => LogicSensor {
                check: u8::read(input)?,
                on: bool::read(input)?,
            },
            3 => {
                let [equipment, dyes, pose, extra] = <[u8; 4]>::read(input)?;
                let items = read_items(input, slots(equipment, dyes, extra))?;
                DisplayDoll {
                    equipment,
                    dyes,
                    pose,
                    extra,
                    items,
                }
            }
            4 => WeaponRack(Wire::read(input)?),
            5 => {
                let mask = u8::read(input)?;
                let items = read_items(input, (mask & 15).count_ones() as usize)?;
                HatRack { mask, items }
            }
            6 => FoodPlatter(Wire::read(input)?),
            7 => Pylon,
            8 => DisplayJar(Wire::read(input)?),
            9 => KiteAnchor(i16::read(input)?),
            10 => CritterAnchor(i16::read(input)?),
            _ => return Err(invalid("unknown tile entity type")),
        };
        Ok(Self { id, position, data })
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        use EntityData::*;
        out.push(match self.data {
            TrainingDummy(_) => 0,
            ItemFrame(_) => 1,
            LogicSensor { .. } => 2,
            DisplayDoll { .. } => 3,
            WeaponRack(_) => 4,
            HatRack { .. } => 5,
            FoodPlatter(_) => 6,
            Pylon => 7,
            DisplayJar(_) => 8,
            KiteAnchor(_) => 9,
            CritterAnchor(_) => 10,
        });
        self.id.write(out)?;
        self.position.write(out)?;
        match &self.data {
            TrainingDummy(n) | KiteAnchor(n) | CritterAnchor(n) => n.write(out),
            ItemFrame(item) | WeaponRack(item) | FoodPlatter(item) | DisplayJar(item) => {
                item.write(out)
            }
            LogicSensor { check, on } => {
                out.push(*check);
                on.write(out)
            }
            DisplayDoll {
                equipment,
                dyes,
                pose,
                extra,
                items,
            } => {
                out.extend_from_slice(&[*equipment, *dyes, *pose, *extra]);
                write_items(items, out, slots(*equipment, *dyes, *extra))
            }
            HatRack { mask, items } => {
                out.push(*mask);
                write_items(items, out, (mask & 15).count_ones() as usize)
            }
            Pylon => Ok(()),
        }
    }
}
