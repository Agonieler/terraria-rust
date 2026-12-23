//! XNA's framed LZX stream. Blocks, code lengths, recent offsets and the
//! 64 KiB history persist across frames. Only the bit cursor is frame-local.

use crate::{Error, Reader, Result};

const FRAME: usize = 32 * 1024;
const WINDOW: usize = 1 << 16;
const MAIN: usize = 256 + 32 * 8;
const LENGTH: usize = 249;

/// LZX consumes the high bits first in each little-endian 16-bit word.
struct Bits<'a> {
    input: Reader<'a>,
    word: u16,
    left: u8,
}

impl Bits<'_> {
    fn read(&mut self, n: u8) -> Result<usize> {
        debug_assert!(n <= 16);
        if n == 0 {
            return Ok(0);
        }
        if n <= self.left {
            self.left -= n;
            return Ok((self.word >> self.left) as usize & ((1 << n) - 1));
        }
        let high = self.word as usize & ((1 << self.left) - 1);
        let low_bits = n - self.left;
        self.word = self.input.u16()?;
        self.left = 16 - low_bits;
        Ok((high << low_bits) | (self.word >> self.left) as usize)
    }
}

#[derive(Default)]
struct Tree {
    // For each code width, the first canonical code and its symbol index.
    first: [usize; 17],
    start: [usize; 17],
    symbols: Vec<usize>,
}

impl Tree {
    fn build(&mut self, lengths: &[u8]) -> Result<()> {
        self.symbols.clear();
        let mut code = 0;
        for width in 1..=16 {
            self.first[width] = code;
            self.start[width] = self.symbols.len();
            for (symbol, &len) in lengths.iter().enumerate() {
                if len as usize == width {
                    self.symbols.push(symbol);
                    code += 1;
                }
            }
            if code > 1 << width {
                return Err(Error("oversubscribed LZX Huffman tree"));
            }
            code <<= 1;
        }
        if code != 0 && code != 1 << 17 {
            return Err(Error("incomplete LZX Huffman tree"));
        }
        Ok(())
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize> {
        let mut code = 0;
        for width in 1..=16 {
            code = (code << 1) | bits.read(1)?;
            let index = self.start[width] + code - self.first[width];
            let end = self
                .start
                .get(width + 1)
                .copied()
                .unwrap_or(self.symbols.len());
            if index < end {
                return Ok(self.symbols[index]);
            }
        }
        Err(Error("invalid LZX Huffman code"))
    }
}

fn read_lengths(bits: &mut Bits<'_>, lengths: &mut [u8]) -> Result<()> {
    let mut pre = [0; 20];
    for len in &mut pre {
        *len = bits.read(4)? as u8;
    }
    let mut tree = Tree::default();
    tree.build(&pre)?;
    let mut i = 0;
    while i < lengths.len() {
        let delta = tree.symbol(bits)?;
        let (count, value) = match delta {
            17 => (bits.read(4)? + 4, 0),
            18 => (bits.read(5)? + 20, 0),
            19 => {
                let count = bits.read(1)? + 4;
                let delta = tree.symbol(bits)?;
                if delta > 16 {
                    return Err(Error("invalid LZX length delta"));
                }
                (count, (lengths[i] + 17 - delta as u8) % 17)
            }
            _ => (1, (lengths[i] + 17 - delta as u8) % 17),
        };
        lengths
            .get_mut(i..i + count)
            .ok_or(Error("LZX length run overflow"))?
            .fill(value);
        i += count;
    }
    Ok(())
}

struct Decoder {
    recent: [usize; 3],
    main_lengths: [u8; MAIN],
    length_lengths: [u8; LENGTH],
    main: Tree,
    length: Tree,
    aligned: Tree,
    kind: usize,
    remaining: usize,
    odd_raw: bool,
}

impl Decoder {
    fn block(&mut self, bits: &mut Bits<'_>) -> Result<()> {
        if self.odd_raw {
            bits.input.byte()?;
            self.odd_raw = false;
        }
        self.kind = bits.read(3)?;
        self.remaining = (bits.read(16)? << 8) | bits.read(8)?;
        if self.remaining == 0 {
            return Err(Error("empty LZX block"));
        }
        match self.kind {
            1 | 2 => {
                if self.kind == 2 {
                    let mut lengths = [0; 8];
                    for len in &mut lengths {
                        *len = bits.read(3)? as u8;
                    }
                    self.aligned.build(&lengths)?;
                }
                read_lengths(bits, &mut self.main_lengths[..256])?;
                read_lengths(bits, &mut self.main_lengths[256..])?;
                self.main.build(&self.main_lengths)?;
                read_lengths(bits, &mut self.length_lengths)?;
                self.length.build(&self.length_lengths)?;
            }
            3 => {
                // Raw data starts after 1..=16 padding bits.
                if bits.left == 0 {
                    bits.input.u16()?;
                }
                bits.left = 0;
                for offset in &mut self.recent {
                    *offset = bits.input.u32()? as usize;
                }
                self.odd_raw = self.remaining % 2 != 0;
            }
            _ => return Err(Error("invalid LZX block type")),
        }
        Ok(())
    }

    fn distance(&mut self, bits: &mut Bits<'_>, slot: usize) -> Result<usize> {
        if slot < 3 {
            self.recent.swap(0, slot);
            return Ok(self.recent[0]);
        }
        // Slots 4,5 have one extra bit, slots 6,7 have two, etc.
        let extra = (slot / 2 - 1) as u8;
        let base = ((2 + (slot & 1)) << extra) - 2;
        let suffix = if self.kind == 2 && extra >= 3 {
            (bits.read(extra - 3)? << 3) | self.aligned.symbol(bits)?
        } else {
            bits.read(extra)?
        };
        let distance = base + suffix;
        self.recent = [distance, self.recent[0], self.recent[1]];
        Ok(distance)
    }

    fn frame(&mut self, bits: &mut Bits<'_>, out: &mut Vec<u8>, end: usize) -> Result<()> {
        while out.len() < end {
            if self.remaining == 0 {
                self.block(bits)?;
            }
            let count = self.remaining.min(end - out.len());
            let stop = out.len() + count;
            if self.kind == 3 {
                out.extend_from_slice(bits.input.take(count)?);
            } else {
                while out.len() < stop {
                    let symbol = self.main.symbol(bits)?;
                    if symbol < 256 {
                        out.push(symbol as u8);
                        continue;
                    }
                    let mut len = (symbol & 7) + 2;
                    if len == 9 {
                        len += self.length.symbol(bits)?;
                    }
                    let distance = self.distance(bits, (symbol - 256) >> 3)?;
                    if distance == 0
                        || distance > WINDOW
                        || distance > out.len()
                        || len > stop - out.len()
                    {
                        return Err(Error("invalid LZX match"));
                    }
                    // History is the untranslated output, including overlapping copies.
                    for _ in 0..len {
                        out.push(out[out.len() - distance]);
                    }
                }
            }
            self.remaining -= count;
        }
        if self.remaining == 0 && self.odd_raw && !bits.input.0.is_empty() {
            bits.input.byte()?;
            self.odd_raw = false;
        }
        if !bits.input.0.is_empty() {
            return Err(Error("unused LZX frame data"));
        }
        Ok(())
    }
}

fn translate(frame: &mut [u8], start: usize, size: i32) {
    let mut i = 0;
    while i + 10 < frame.len() {
        if frame[i] != 0xe8 {
            i += 1;
            continue;
        }
        let pos = (start + i) as i32;
        let operand = &mut frame[i + 1..i + 5];
        let absolute = i32::from_le_bytes(operand[..].try_into().unwrap());
        if absolute >= -pos && absolute < size {
            let relative = if absolute >= 0 {
                absolute - pos
            } else {
                absolute + size
            };
            operand.copy_from_slice(&relative.to_le_bytes());
        }
        i += 5;
    }
}

/// Decode the bytes following the XNB decompressed-size field.
pub fn decompress(bytes: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut input = Reader(bytes);
    let mut decoder = Decoder {
        recent: [1; 3],
        main_lengths: [0; MAIN],
        length_lengths: [0; LENGTH],
        main: Tree::default(),
        length: Tree::default(),
        aligned: Tree::default(),
        kind: 0,
        remaining: 0,
        odd_raw: false,
    };
    let mut out = Vec::new();
    let mut e8_size = 0;
    let mut translate_frames = Vec::new();
    while out.len() < expected {
        let first = input.byte()?;
        let (size, packed) = if first == 0xff {
            (
                input.u16()?.swap_bytes() as usize,
                input.u16()?.swap_bytes() as usize,
            )
        } else {
            (FRAME, u16::from_be_bytes([first, input.byte()?]) as usize)
        };
        if size == 0 || size > FRAME || size > expected - out.len() || packed == 0 {
            return Err(Error("invalid LZX frame size"));
        }
        let mut bits = Bits {
            input: Reader(input.take(packed)?),
            word: 0,
            left: 0,
        };
        if out.is_empty() && bits.read(1)? != 0 {
            e8_size = ((bits.read(16)? << 16) | bits.read(16)?) as i32;
        }
        let end = out.len() + size;
        if e8_size > 0 && translate_frames.len() < 32768 {
            translate_frames.push(out.len()..end);
        }
        decoder.frame(&mut bits, &mut out, end)?;
    }
    if decoder.remaining != 0 || !matches!(input.0, [] | [0, 0] | [0, 0, 0, 0, 0]) {
        return Err(Error("inconsistent LZX stream length"));
    }
    for range in translate_frames {
        let start = range.start;
        translate(&mut out[range], start, e8_size);
    }
    Ok(out)
}
