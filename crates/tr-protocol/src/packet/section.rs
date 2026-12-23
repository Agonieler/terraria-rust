//! Message 10 is one raw RFC 1951 stream. Its first twelve *inflated*
//! bytes describe the section. Preserve the stream for exact re-encoding.

use super::{BinaryReader, PacketError};
use PacketError::InvalidSection;
use tr_core::Rect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileSection {
    bounds: Rect,
    compressed: Vec<u8>,
}

impl TileSection {
    /// Validate the DEFLATE stream and decode its bounds. Individual tile
    /// records, chests and entities remain opaque.
    pub fn decode(compressed: &[u8]) -> Result<Self, PacketError> {
        let header = section_header(compressed)?;
        let mut reader = BinaryReader::new(&header);
        let x = reader.read_i32()?;
        let y = reader.read_i32()?;
        let width = reader.read_i16()?;
        let height = reader.read_i16()?;
        if x < 0 || y < 0 || width <= 0 || height <= 0 {
            return Err(InvalidSection("invalid rectangle"));
        }
        Ok(Self {
            bounds: Rect::new(x, y, width as u32, height as u32),
            compressed: compressed.to_vec(),
        })
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn compressed(&self) -> &[u8] {
        &self.compressed
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: usize) -> Result<usize, PacketError> {
        let mut value = 0;
        for shift in 0..count {
            let byte = self
                .bytes
                .get(self.pos / 8)
                .ok_or(InvalidSection("truncated stream"))?;
            value |= usize::from((byte >> (self.pos % 8)) & 1) << shift;
            self.pos += 1;
        }
        Ok(value)
    }
}

// Canonical codes ordered by length, then symbol. RFC 1951 limits
// literal and distance codes to 15 bits and code lengths to 7 bits.
struct Tree {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Tree {
    fn new(lengths: &[usize], allow_single: bool) -> Result<Self, PacketError> {
        let mut counts = [0; 16];
        let mut symbols = Vec::with_capacity(lengths.len());
        let mut space = 1;
        for (bits, count) in counts.iter_mut().enumerate().skip(1) {
            for (symbol, &len) in lengths.iter().enumerate() {
                if len == bits {
                    *count += 1;
                    symbols.push(symbol);
                }
            }
            space = (space * 2usize)
                .checked_sub(*count)
                .ok_or(InvalidSection("oversubscribed tree"))?;
        }
        if space != 0 && !(allow_single && symbols.len() <= 1 && counts[1] == symbols.len()) {
            return Err(InvalidSection("incomplete tree"));
        }
        Ok(Self { counts, symbols })
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, PacketError> {
        let mut offset = 0;
        let mut code = 0;
        for &count in &self.counts[1..] {
            code = (code << 1) | bits.read(1)?;
            if code < count {
                return Ok(self.symbols[offset + code]);
            }
            code -= count;
            offset += count;
        }
        Err(InvalidSection("invalid Huffman code"))
    }
}

fn dynamic_trees(bits: &mut Bits<'_>) -> Result<(Tree, Tree), PacketError> {
    let literals = bits.read(5)? + 257;
    let distances = bits.read(5)? + 1;
    let codes = bits.read(4)? + 4;
    if literals > 286 {
        return Err(InvalidSection("too many literal codes"));
    }
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut lengths = [0; 19];
    for &idx in &order[..codes] {
        lengths[idx] = bits.read(3)?;
    }
    let tree = Tree::new(&lengths, false)?;
    let total = literals + distances;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let (length, repeat) = match tree.symbol(bits)? {
            16 => (
                *lengths
                    .last()
                    .ok_or(InvalidSection("missing previous code"))?,
                bits.read(2)? + 3,
            ),
            17 => (0, bits.read(3)? + 3),
            18 => (0, bits.read(7)? + 11),
            value => (value, 1),
        };
        if lengths.len() + repeat > total {
            return Err(InvalidSection("code length overrun"));
        }
        lengths.resize(lengths.len() + repeat, length);
    }
    if lengths[256] == 0 {
        return Err(InvalidSection("missing end of block code"));
    }
    Ok((
        Tree::new(&lengths[..literals], true)?,
        Tree::new(&lengths[literals..], true)?,
    ))
}

fn back_reference(
    code: usize,
    distances: &Tree,
    bits: &mut Bits<'_>,
) -> Result<(usize, usize), PacketError> {
    const LENGTHS: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    let idx = code - 257;
    let base = LENGTHS.get(idx).ok_or(InvalidSection("reserved length"))?;
    let extra = if code == 285 {
        0
    } else {
        (idx / 4).saturating_sub(1)
    };
    let length = base + bits.read(extra)?;
    let d = distances.symbol(bits)?;
    let distance = match d {
        0..=3 => d + 1,
        4..=29 => {
            let extra = d / 2 - 1;
            1 + ((2 + d % 2) << extra) + bits.read(extra)?
        }
        _ => return Err(InvalidSection("reserved distance")),
    };
    Ok((length, distance))
}

fn section_header(bytes: &[u8]) -> Result<[u8; 12], PacketError> {
    let mut bits = Bits { bytes, pos: 0 };
    let mut header = [0; 12];
    // Count all output for distance checks, but never expand the tile body.
    let mut written = 0usize;
    loop {
        let last = bits.read(1)? != 0;
        let kind = bits.read(2)?;
        if kind == 0 {
            bits.pos = bits.pos.next_multiple_of(8);
            let len = bits.read(16)?;
            if len ^ bits.read(16)? != 0xffff {
                return Err(InvalidSection("invalid stored length"));
            }
            let start = bits.pos / 8;
            let data = bytes
                .get(start..start + len)
                .ok_or(InvalidSection("truncated stored block"))?;
            let n = len.min(header.len().saturating_sub(written));
            if n > 0 {
                header[written..written + n].copy_from_slice(&data[..n]);
            }
            written = written.saturating_add(len);
            bits.pos += len * 8;
        } else {
            let (literals, distances) = match kind {
                1 => {
                    let mut lengths = [8; 288];
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    (Tree::new(&lengths, false)?, Tree::new(&[5; 32], false)?)
                }
                2 => dynamic_trees(&mut bits)?,
                _ => return Err(InvalidSection("reserved block type")),
            };
            loop {
                match literals.symbol(&mut bits)? {
                    byte @ 0..=255 => {
                        if written < header.len() {
                            header[written] = byte as u8;
                        }
                        written = written.saturating_add(1);
                    }
                    256 => break,
                    code => {
                        let (len, distance) = back_reference(code, &distances, &mut bits)?;
                        if distance > written {
                            return Err(InvalidSection("distance exceeds history"));
                        }
                        let end = written.saturating_add(len);
                        for i in written..end.min(header.len()) {
                            header[i] = header[i - distance];
                        }
                        written = end;
                    }
                }
            }
        }
        if last {
            if bits.pos.div_ceil(8) != bytes.len() || written <= header.len() {
                return Err(InvalidSection("trailing bytes or missing tile data"));
            }
            return Ok(header);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_fixed_dynamic_and_stored_streams_losslessly() {
        // Synthetic (400,150,200,150) header with a short body or 20,000 twos.
        let fixed = [
            155, 192, 200, 192, 48, 141, 129, 129, 225, 4, 136, 100, 100, 2, 0,
        ];
        let dynamic = [
            237, 196, 33, 1, 0, 32, 0, 192, 176, 67, 127, 129, 34, 19, 177, 32, 6, 98, 19, 91, 163,
            118, 117, 222, 19, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 47, 92,
        ];
        let stored = [
            0, 4, 0, 251, 255, 144, 1, 0, 0, 1, 9, 0, 246, 255, 150, 0, 0, 0, 200, 0, 150, 0, 0,
        ];
        for bytes in [fixed.as_slice(), &dynamic, &stored] {
            let section = TileSection::decode(bytes).unwrap();
            assert_eq!(section.bounds(), Rect::new(400, 150, 200, 150));
            assert_eq!(section.compressed(), bytes);
            for end in 0..bytes.len() {
                assert!(TileSection::decode(&bytes[..end]).is_err());
            }
            let mut extra = bytes.to_vec();
            extra.push(0);
            assert!(TileSection::decode(&extra).is_err());
        }
    }

    #[test]
    fn rejects_invalid_compression_and_invalid_rectangles() {
        for invalid in [
            &[7][..],
            &[1, 1, 0, 0, 0, 0],
            &[3, 2, 0],
            &[5, 0, 0, 0],
            &[3, 0],
        ] {
            assert!(TileSection::decode(invalid).is_err());
        }
        let mut bytes = [1, 13, 0, 242, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0];
        assert!(TileSection::decode(&bytes).is_err());
        bytes[13] = 1;
        bytes[8] = 128;
        assert!(TileSection::decode(&bytes).is_err());
    }
}
