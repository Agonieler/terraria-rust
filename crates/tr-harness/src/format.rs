//! Byte-for-byte save comparisons and first-difference reporting.
use std::fmt;
pub use tr_format::world::TileIds;
use tr_format::world::{SECTIONS, World};

#[derive(Debug, PartialEq, Eq)]
pub struct Difference {
    pub offset: usize,
    pub section: &'static str,
    pub expected: Option<u8>,
    pub actual: Option<u8>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let byte =
            |value: Option<u8>| value.map_or_else(|| "EOF".to_string(), |b| format!("0x{b:02x}"));
        write!(
            f,
            "first difference at byte {} in {} (expected {}, got {})",
            self.offset,
            self.section,
            byte(self.expected),
            byte(self.actual)
        )
    }
}

pub fn first_difference(
    expected: &[u8],
    actual: &[u8],
    offsets: &[usize; SECTIONS.len()],
) -> Option<Difference> {
    let offset = expected
        .iter()
        .zip(actual)
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| expected.len().min(actual.len()));
    if offset == expected.len() && offset == actual.len() {
        return None;
    }
    let section = match offsets.partition_point(|&start| start <= offset) {
        0 => "file format header",
        n => SECTIONS[n - 1],
    };
    Some(Difference {
        offset,
        section,
        expected: expected.get(offset).copied(),
        actual: actual.get(offset).copied(),
    })
}

pub fn summary(world: &World, len: usize) -> String {
    use std::fmt::Write;
    let h = &world.header;
    let runs: usize = world.columns.iter().map(Vec::len).sum();
    let active: usize = world
        .columns
        .iter()
        .flatten()
        .filter(|r| r.ids.tile.is_some())
        .map(|r| 1 + usize::from(r.repeats))
        .sum();
    let mut s = format!(
        "Terraria {} release {} revision {}\nWorld {:?} (ID {}), seed {:?}, {} x {}\nTiles {} ({} active, {} runs)\nChests {}, signs {}, NPCs {} ({} town, {} pillars, {} shimmered IDs), entities {}\nPressure plates {}, rooms {}, bestiary {} kills / {} seen / {} chatted, creative powers {}\n",
        tr_core::VERSION,
        tr_core::CUR_RELEASE,
        world.metadata.revision,
        h.name,
        h.id,
        h.seed,
        h.width,
        h.height,
        h.width * h.height,
        active,
        runs,
        world.chests.len(),
        world.signs.len(),
        world.npcs.town.len() + world.npcs.pillars.len(),
        world.npcs.town.len(),
        world.npcs.pillars.len(),
        world.npcs.shimmered.len(),
        world.entities.len(),
        world.plates.len(),
        world.rooms.len(),
        world.bestiary.kills.len(),
        world.bestiary.seen.len(),
        world.bestiary.chatted.len(),
        world.powers.len()
    );
    writeln!(
        s,
        "Section offsets (end exclusive), {} frame flags",
        world.frame_important.len()
    )
    .unwrap();
    for (i, name) in SECTIONS.iter().enumerate() {
        let end = world.offsets.get(i + 1).copied().unwrap_or(len);
        writeln!(s, "  {i:2} {name:25} {:>9}..{end}", world.offsets[i]).unwrap();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locates_boundary_and_eof() {
        let offsets = std::array::from_fn(|i| i + 1);
        assert_eq!(first_difference(b"a", b"a", &offsets), None);
        assert_eq!(
            first_difference(b"x", b"y", &offsets).unwrap().section,
            "file format header"
        );
        let diff = first_difference(b"abc", b"ab", &offsets).unwrap();
        assert_eq!((diff.offset, diff.section, diff.actual), (2, "tiles", None));
        assert_eq!(
            first_difference(b"a", b"ab", &offsets).unwrap().expected,
            None
        );
    }
}
