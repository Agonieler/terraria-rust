//! Pure Rust XNA 4.0 XNB decoding for Texture2D, SpriteFont, and SoundEffect.
//! Handle both uncompressed and LZX-compressed payloads here.

/// Borrowed view of a decoded RGBA texture level, in row-major order.
pub struct TextureLevel<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [tr_core::Color],
}
