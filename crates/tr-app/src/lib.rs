//! Thin application composition root shared by desktop and Android arm64.
//!
//! The shell will own startup, platform I/O, and adapters between assets, saves,
//! network frames, simulation, UI, and rendering. The cdylib target reserves
//! the Android library boundary. Platform entry points are still pending.

/// Boundary types shared by the desktop and mobile adapters.
pub mod platform {
    pub use tr_assets::xnb::TextureLevel;
    pub use tr_core::VERSION;
    pub use tr_format::world::TileIds;
    pub use tr_protocol::packet::Packet;
    pub use tr_render::Renderer;
    pub use tr_sim::tiles::TileGrid;
    pub use tr_ui::touch::Touch;
}
