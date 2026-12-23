//! Renderer boundary for desktop and Android arm64. The planned wgpu backend
//! will target Vulkan on Android. It accepts prepared resources and frame data
//! from the app. No GPU backend or shader compiler is linked yet.

pub mod atlas;
pub mod background;
pub mod batch;
pub mod lighting;
pub mod software;

pub use background::{
    Biome, DepthLayer, ParallaxLayer, SkyBody, SkyGradient, SkyState, TRANSITION_BAND_PX,
};
pub use batch::{
    Camera2D, DrawList, HalfBrick, QuadBatch, QuadVertex, RenderLayer, TILE_SIZE, TILE_SIZE_PX,
    TexturedQuad, TileSlope, TileVertex,
};
pub use lighting::{LightBuffer, LightingMode, clamp_brightness};

use std::convert::Infallible;
use tr_core::Rect;

/// Interface for submitting one borrowed frame to a rendering backend.
pub trait Renderer {
    /// Draw data supplied by the application.
    type Frame: ?Sized;
    /// Backend-specific submission failure.
    type Error;

    /// Render one frame without advancing simulation time.
    fn render(&mut self, viewport: tr_core::Rect, frame: &Self::Frame) -> Result<(), Self::Error>;
}

/// Complete backend-agnostic description of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FramePlan {
    /// Camera mapping world pixels to screen pixels.
    pub camera: Camera2D,
    /// Sky, biome, and depth-transition state.
    pub sky: SkyState,
    /// Ordered textured quads for this frame.
    pub draw_list: DrawList,
    /// Tile light grid covering the visible region.
    pub lights: LightBuffer,
}

impl FramePlan {
    /// Construct a frame plan from its four inputs.
    pub fn new(camera: Camera2D, sky: SkyState, draw_list: DrawList, lights: LightBuffer) -> Self {
        Self {
            camera,
            sky,
            draw_list,
            lights,
        }
    }

    /// Expand queued quads into screen-space vertices and indices.
    pub fn expand_draw_list(&self) -> (Vec<QuadVertex>, Vec<u32>) {
        self.draw_list.expand(&self.camera)
    }
}

/// Renderer that accepts every frame and produces no output.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullRenderer;

impl NullRenderer {
    /// Create a null renderer.
    pub const fn new() -> Self {
        Self
    }
}

impl Renderer for NullRenderer {
    type Frame = FramePlan;
    type Error = Infallible;

    fn render(&mut self, _viewport: Rect, _frame: &Self::Frame) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// One rendered submission captured by [`RecordingRenderer`].
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedFrame {
    /// Viewport passed to [`Renderer::render`].
    pub viewport: Rect,
    /// Cloned frame plan supplied to [`Renderer::render`].
    pub frame: FramePlan,
}

/// Renderer that clones each submitted [`FramePlan`] for tests and tooling.
#[derive(Clone, Debug, Default)]
pub struct RecordingRenderer {
    frames: Vec<RecordedFrame>,
}

impl RecordingRenderer {
    /// Create an empty recording renderer.
    pub const fn new() -> Self {
        Self { frames: Vec::new() }
    }

    /// All frames recorded so far in submission order.
    pub fn frames(&self) -> &[RecordedFrame] {
        &self.frames
    }

    /// Number of recorded frames.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether no frames have been recorded.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Most recently recorded frame, if any.
    pub fn last(&self) -> Option<&RecordedFrame> {
        self.frames.last()
    }

    /// Remove all recorded frames.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Take ownership of all recorded frames, leaving the renderer empty.
    pub fn take_frames(&mut self) -> Vec<RecordedFrame> {
        std::mem::take(&mut self.frames)
    }
}

impl Renderer for RecordingRenderer {
    type Frame = FramePlan;
    type Error = Infallible;

    fn render(&mut self, viewport: Rect, frame: &Self::Frame) -> Result<(), Self::Error> {
        self.frames.push(RecordedFrame {
            viewport,
            frame: frame.clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{Color, IVec2, Vec2};

    fn sample_plan() -> FramePlan {
        let camera = Camera2D::new(Vec2::new(160.0, 90.0), 2.0, Rect::new(0, 0, 320, 180));
        let sky = SkyState {
            biome: Biome::Desert,
            ..SkyState::default()
        };

        let mut draw_list = DrawList::new();
        draw_list.push(
            TexturedQuad::new(
                Rect::new(140, 70, 16, 16),
                Vec2::ZERO,
                Vec2::new(1.0, 1.0),
                RenderLayer::Tiles,
            )
            .with_tint(Color::WHITE),
        );

        let mut lights = LightBuffer::from_tile_bounds(Rect::new(4, 1, 12, 8));
        assert!(lights.set(0, 0, [1.0, 0.5, 0.25]));

        FramePlan::new(camera, sky, draw_list, lights)
    }

    #[test]
    fn null_renderer_accepts_frames() {
        let mut renderer = NullRenderer::new();
        let plan = sample_plan();
        let result = renderer.render(Rect::new(0, 0, 1280, 720), &plan);
        assert!(result.is_ok());
        let mut default_renderer = NullRenderer;
        assert!(
            default_renderer
                .render(Rect::new(0, 0, 1, 1), &FramePlan::default())
                .is_ok()
        );
    }

    #[test]
    fn recording_renderer_clones_frames_and_tracks_viewports() {
        let mut renderer = RecordingRenderer::new();
        assert!(renderer.is_empty());
        assert_eq!(renderer.len(), 0);
        assert!(renderer.last().is_none());

        let mut plan = sample_plan();
        let viewport_a = Rect::new(0, 0, 1280, 720);
        renderer
            .render(viewport_a, &plan)
            .expect("recording is infallible");

        plan.draw_list.push(TexturedQuad::default());
        plan.sky.day_time = false;
        let viewport_b = Rect::new(10, 20, 640, 360);
        renderer
            .render(viewport_b, &plan)
            .expect("recording is infallible");

        assert_eq!(renderer.len(), 2);
        assert!(!renderer.is_empty());
        let frames = renderer.frames();
        assert_eq!(frames[0].viewport, viewport_a);
        assert_eq!(frames[0].frame.draw_list.len(), 1);
        assert!(frames[0].frame.sky.day_time);
        assert_eq!(frames[1].viewport, viewport_b);
        assert_eq!(frames[1].frame.draw_list.len(), 2);
        assert!(!frames[1].frame.sky.day_time);
        assert_eq!(frames[1].frame.camera, plan.camera);
        assert_eq!(frames[1].frame.lights, plan.lights);
        assert_eq!(frames[1].frame.lights.origin, IVec2::new(4, 1));
        assert_eq!(renderer.last(), Some(&frames[1]));

        let taken = renderer.take_frames();
        assert_eq!(taken.len(), 2);
        assert!(renderer.is_empty());

        renderer
            .render(viewport_a, &plan)
            .expect("recording is infallible");
        renderer.clear();
        assert!(renderer.is_empty());
    }

    #[test]
    fn frame_plan_expands_draw_list_with_camera() {
        let plan = sample_plan();
        let (vertices, indices) = plan.expand_draw_list();
        assert_eq!(vertices.len(), 4);
        assert_eq!(indices, vec![0, 1, 2, 0, 2, 3]);

        // Camera center (160, 90) maps to viewport center (160, 90) at
        // zoom 2, so world (140, 70) maps to (120, 50).
        assert!((vertices[0].position.x - 120.0).abs() <= 1e-4);
        assert!((vertices[0].position.y - 50.0).abs() <= 1e-4);
    }

    #[test]
    fn frame_plan_default_is_empty() {
        let plan = FramePlan::default();
        assert_eq!(plan.draw_list.len(), 0);
        assert_eq!(plan.lights.width, 0);
        assert_eq!(plan.sky.biome, Biome::Forest);
        assert_eq!(plan.camera.effective_zoom(), 1.0);
        let (vertices, indices) = plan.expand_draw_list();
        assert!(vertices.is_empty());
        assert!(indices.is_empty());
    }

    #[test]
    fn generic_renderer_helper_accepts_both_implementations() {
        fn submit<R>(renderer: &mut R, frame: &FramePlan) -> Result<(), R::Error>
        where
            R: Renderer<Frame = FramePlan>,
        {
            renderer.render(Rect::new(0, 0, 32, 32), frame)
        }

        let plan = sample_plan();
        let mut null = NullRenderer::new();
        assert!(submit(&mut null, &plan).is_ok());

        let mut recording = RecordingRenderer::new();
        assert!(submit(&mut recording, &plan).is_ok());
        assert_eq!(recording.len(), 1);
    }
}
