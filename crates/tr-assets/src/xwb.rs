//! XACT 3 wave banks. Audio and optional segment data borrow the input.

use crate::{Error, Reader, Result};

const COMPACT: u32 = 0x0002_0000;

#[derive(Debug, Clone, Copy, Default)]
pub struct Segment {
    pub offset: u32,
    pub length: u32,
}

impl Segment {
    pub fn data(self, bytes: &[u8]) -> Result<&[u8]> {
        bytes
            .get(self.offset as usize..)
            .and_then(|tail| tail.get(..self.length as usize))
            .ok_or(Error("XWB segment outside input"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Pcm,
    Xma,
    Adpcm,
    Wma,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiniFormat {
    pub raw: u32,
    pub codec: Codec,
    pub channels: u8,
    pub sample_rate: u32,
    pub block_align: u32,
    pub bits_per_sample: u8,
}

impl MiniFormat {
    pub fn decode(raw: u32) -> Result<Self> {
        let channels = ((raw >> 2) & 7) as u8;
        let sample_rate = (raw >> 5) & 0x3ffff;
        if channels == 0 || sample_rate == 0 {
            return Err(Error("invalid XWB mini format"));
        }
        let align = (raw >> 23) & 255;
        let (codec, block_align, bits_per_sample) = match raw & 3 {
            0 => (Codec::Pcm, align, if raw >> 31 == 0 { 8 } else { 16 }),
            1 => (Codec::Xma, u32::from(channels) * 2, 16),
            2 => (Codec::Adpcm, (align + 22) * u32::from(channels), 4),
            _ => {
                // WMA stores an index into XACT's block size table.
                let sizes = [
                    929, 1487, 1280, 2230, 8917, 8192, 4459, 5945, 2304, 1536, 1485, 1008, 2731,
                    4096, 6827, 5462, 1280,
                ];
                let size = *sizes
                    .get((align & 31) as usize)
                    .ok_or(Error("invalid WMA alignment"))?;
                (Codec::Wma, size, 16)
            }
        };
        if block_align == 0 {
            return Err(Error("invalid XWB block alignment"));
        }
        Ok(Self {
            raw,
            codec,
            channels,
            sample_rate,
            block_align,
            bits_per_sample,
        })
    }
}

#[derive(Debug)]
pub struct Entry<'a> {
    pub flags: u8,
    pub format: MiniFormat,
    pub duration_samples: Option<u32>,
    /// Relative to the wave data segment.
    pub offset: u32,
    pub data: &'a [u8],
    pub loop_start: u32,
    pub loop_length: u32,
    pub name: Option<&'a str>,
}

#[derive(Debug)]
pub struct WaveBank<'a> {
    pub version: u32,
    pub header_version: u32,
    /// Bank information, entry metadata, seek tables, names, wave data.
    pub segments: [Segment; 5],
    pub flags: u32,
    pub name: &'a str,
    pub alignment: u32,
    pub entries: Vec<Entry<'a>>,
}

fn name(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes.split(|&b| b == 0).next().unwrap())
        .map_err(|_| Error("invalid XWB name"))
}

fn compact_position(word: u32, alignment: u32) -> Result<u32> {
    (word & 0x1f_ffff)
        .checked_mul(alignment)
        .ok_or(Error("XWB compact offset overflow"))
}

pub fn decode(bytes: &[u8]) -> Result<WaveBank<'_>> {
    let mut header = Reader(bytes);
    if header.take(4)? != b"WBND" {
        return Err(Error("bad XWB magic"));
    }
    let version = header.u32()?;
    let header_version = header.u32()?;
    let mut segments = [Segment::default(); 5];
    for s in &mut segments {
        s.offset = header.u32()?;
        s.length = header.u32()?;
        s.data(bytes)?;
    }
    for (i, s) in segments.iter().enumerate() {
        if s.length != 0
            && (s.offset < 52
                || segments[..i].iter().any(|p| {
                    p.length != 0
                        && u64::from(s.offset) < u64::from(p.offset) + u64::from(p.length)
                        && u64::from(p.offset) < u64::from(s.offset) + u64::from(s.length)
                }))
        {
            return Err(Error("overlapping XWB segments"));
        }
    }
    let mut bank = Reader(segments[0].data(bytes)?);
    let flags = bank.u32()?;
    let count = bank.u32()? as usize;
    let bank_name = name(bank.take(64)?)?;
    let stride = bank.u32()? as usize;
    let name_stride = bank.u32()? as usize;
    let alignment = bank.u32()?;
    let format = bank.u32()?;
    let compact = flags & COMPACT != 0;
    let metadata = segments[1].data(bytes)?;
    let names = segments[3].data(bytes)?;
    let audio = segments[4].data(bytes)?;
    if alignment == 0
        || stride < if compact { 4 } else { 24 }
        || count > metadata.len() / stride
        || (!names.is_empty() && (name_stride == 0 || count > names.len() / name_stride))
    {
        return Err(Error("invalid XWB table sizes"));
    }
    let mut entries = Vec::new();
    for i in 0..count {
        let mut record = Reader(&metadata[i * stride..]);
        let word = record.u32()?;
        let (entry_flags, duration_samples, format, offset, length, loop_start, loop_length) =
            if compact {
                // Low 21 bits count aligned units. The high 11 bits subtract
                // trailing padding from the distance to the next entry.
                let offset = compact_position(word, alignment)?;
                let end = if i + 1 == count {
                    segments[4].length
                } else {
                    compact_position(Reader(&metadata[(i + 1) * stride..]).u32()?, alignment)?
                };
                let length = end
                    .checked_sub(offset)
                    .and_then(|v| v.checked_sub(word >> 21))
                    .ok_or(Error("invalid compact XWB region"))?;
                (0, None, MiniFormat::decode(format)?, offset, length, 0, 0)
            } else {
                (
                    (word & 15) as u8,
                    Some(word >> 4),
                    MiniFormat::decode(record.u32()?)?,
                    record.u32()?,
                    record.u32()?,
                    record.u32()?,
                    record.u32()?,
                )
            };
        let data = Segment { offset, length }.data(audio)?;
        let name = if names.is_empty() {
            None
        } else {
            Some(name(&names[i * name_stride..(i + 1) * name_stride])?)
        };
        entries.push(Entry {
            flags: entry_flags,
            format,
            duration_samples,
            offset,
            data,
            loop_start,
            loop_length,
            name,
        });
    }
    Ok(WaveBank {
        version,
        header_version,
        segments,
        flags,
        name: bank_name,
        alignment,
        entries,
    })
}
