//! Little-endian primitives and .NET length-prefixed UTF-8.
use std::io::{Error, ErrorKind, Result};

pub(crate) fn invalid(message: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, message)
}

pub(crate) fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (part, rest) = input
        .split_at_checked(len)
        .ok_or_else(|| Error::new(ErrorKind::UnexpectedEof, "truncated save record"))?;
    *input = rest;
    Ok(part)
}

pub(crate) trait Wire: Sized {
    fn read(input: &mut &[u8]) -> Result<Self>;
    fn write(&self, out: &mut Vec<u8>) -> Result<()>;
}

macro_rules! numbers {
    ($($ty:ty),*) => {$(
        impl Wire for $ty {
            fn read(input: &mut &[u8]) -> Result<Self> {
                let bytes = take(input, size_of::<Self>())?;
                Ok(Self::from_le_bytes(bytes.try_into().unwrap()))
            }
            fn write(&self, out: &mut Vec<u8>) -> Result<()> {
                out.extend_from_slice(&self.to_le_bytes());
                Ok(())
            }
        }
    )*};
}
numbers!(u8, i16, u16, i32, u32, i64, u64, f32, f64);

impl Wire for bool {
    fn read(input: &mut &[u8]) -> Result<Self> {
        match u8::read(input)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid boolean")),
        }
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        out.push(u8::from(*self));
        Ok(())
    }
}

impl Wire for String {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let mut len = 0;
        for shift in (0..=28).step_by(7) {
            let byte = u8::read(input)?;
            if (shift == 28 && byte > 7) || (shift > 0 && byte == 0) {
                return Err(invalid("invalid 7-bit string length"));
            }
            len |= usize::from(byte & 127) << shift;
            if byte < 128 {
                return std::str::from_utf8(take(input, len)?)
                    .map(str::to_owned)
                    .map_err(|_| invalid("invalid UTF-8"));
            }
        }
        Err(invalid("unterminated string length"))
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        let mut len = i32::try_from(self.len()).map_err(|_| invalid("string too long"))?;
        while len >= 128 {
            out.push(len as u8 | 128);
            len >>= 7;
        }
        out.push(len as u8);
        out.extend_from_slice(self.as_bytes());
        Ok(())
    }
}

impl<T: Wire + Default + Copy, const N: usize> Wire for [T; N] {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let mut items = [T::default(); N];
        for item in &mut items {
            *item = T::read(input)?;
        }
        Ok(items)
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        for item in self {
            item.write(out)?;
        }
        Ok(())
    }
}

// All list elements on disk take at least one byte. Never reserve from an
// untrusted count. The caller bounds input to the containing section.
pub(crate) fn read_list<L: Wire + TryInto<usize>, T: Wire>(input: &mut &[u8]) -> Result<Vec<T>> {
    let n = L::read(input)?
        .try_into()
        .map_err(|_| invalid("negative count"))?;
    if n > input.len() {
        return Err(invalid("count exceeds section"));
    }
    let mut items = Vec::new();
    for _ in 0..n {
        items.push(T::read(input)?);
    }
    Ok(items)
}
pub(crate) fn write_list<L: Wire + TryFrom<usize>, T: Wire>(
    items: &[T],
    out: &mut Vec<u8>,
) -> Result<()> {
    L::try_from(items.len())
        .map_err(|_| invalid("too many records"))?
        .write(out)?;
    for item in items {
        item.write(out)?;
    }
    Ok(())
}

impl<T: Wire> Wire for Vec<T> {
    fn read(input: &mut &[u8]) -> Result<Self> {
        read_list::<i32, _>(input)
    }
    fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        write_list::<i32, _>(self, out)
    }
}

// Declare ordered fields once for both directions. A list uses an i32
// element count unless a different prefix width follows =>.
macro_rules! record {
    ($name:ident { $($(#[$meta:meta])* $field:ident : $ty:ty $(=> $prefix:ty)?),* $(,)? }) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $($(#[$meta])* pub $field: $ty,)* }
        impl Wire for $name {
            fn read(input: &mut &[u8]) -> std::io::Result<Self> {
                Ok(Self { $($field: record!(@read input $(, $prefix)?)?,)* })
            }
            fn write(&self, out: &mut Vec<u8>) -> std::io::Result<()> {
                $(record!(@write self.$field, out $(, $prefix)?)?;)*
                Ok(())
            }
        }
    };
    (@read $i:ident) => { Wire::read($i) };
    (@read $i:ident, $p:ty) => { $crate::binary::read_list::<$p,_>($i) };
    (@write $v:expr, $o:ident) => { $v.write($o) };
    (@write $v:expr, $o:ident, $p:ty) => { $crate::binary::write_list::<$p,_>(&$v,$o) };
}

record!(Metadata {
    revision: u32,
    /// Bit zero indicates a favorite. Preserve all reserved bits.
    favorite_flags: u64,
});

impl Metadata {
    pub fn is_favorite(&self) -> bool {
        self.favorite_flags & 1 != 0
    }

    /// Change only the favorite bit, retaining the rest of the file flags.
    pub fn set_favorite(&mut self, favorite: bool) {
        self.favorite_flags = (self.favorite_flags & !1) | u64::from(favorite);
    }

    pub(crate) fn decode(input: &mut &[u8], kind: u8) -> Result<Self> {
        tr_core::check_release(i32::read(input)?)
            .map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
        if take(input, 7)? != b"relogic" || u8::read(input)? != kind {
            return Err(invalid("wrong save magic or file type"));
        }
        Self::read(input)
    }
    pub(crate) fn encode(&self, out: &mut Vec<u8>, kind: u8) -> Result<()> {
        tr_core::CUR_RELEASE.write(out)?;
        out.extend_from_slice(b"relogic");
        out.push(kind);
        self.write(out)
    }
}
