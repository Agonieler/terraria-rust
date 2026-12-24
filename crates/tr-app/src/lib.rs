//! Shared desktop and Android shell for headless previews and optional GPU play.

pub mod audio;
#[cfg(feature = "gpu")]
pub mod audio_output;
pub mod entity_renderer;
pub mod font_renderer;
pub mod game_driver;
pub mod gpu_scene;
#[cfg(feature = "gpu")]
pub mod gpu_shell;
pub mod live_client;
pub mod mod_bridge;
pub mod play_ui;
pub mod renderer;
pub mod save_bridge;
pub mod save_manager;
pub mod texture_cache;
pub mod ui_renderer;
pub mod ui_screens;
pub mod vfx_renderer;
pub mod world_bridge;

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
