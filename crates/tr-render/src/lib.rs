//! Renderer boundary for desktop and Android arm64. The planned wgpu backend
//! will target Vulkan on Android. It accepts prepared resources and frame data
//! from the app. No GPU backend or shader compiler is linked yet.

pub mod background;
pub mod batch;
pub mod lighting;

/// Interface for submitting one borrowed frame to a rendering backend.
pub trait Renderer {
    /// Draw data supplied by the application.
    type Frame: ?Sized;
    /// Backend-specific submission failure.
    type Error;

    /// Render one frame without advancing simulation time.
    fn render(&mut self, viewport: tr_core::Rect, frame: &Self::Frame) -> Result<(), Self::Error>;
}
