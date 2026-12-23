//! Mobile touch layout and gesture translation.

/// A contact in viewport pixels, after platform coordinate conversion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub position: tr_core::Vec2,
}
