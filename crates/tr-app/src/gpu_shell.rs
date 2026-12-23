//! Shared winit event loop. Only the window and its GPU resources live for
//! one resume interval. A suspended application retains its session and cache.

use crate::{
    audio_output::{LiveAudioOutput, load_bindings},
    entity_renderer::EntityScene,
    game_driver::{FIXED_DT, FrameControl, GameDriver, RawDesktopInput},
    gpu_scene::GpuSceneCompiler,
    play_ui::{PlayUi, touch_layout},
    save_bridge::world_to_session,
    texture_cache::TextureCache,
    ui_renderer::render_full_ui,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tr_core::{NpcId, Rect, Vec2};
use tr_format::world::{World, WorldHeader};
use tr_render::{atlas::CompiledFrame, gpu::WgpuRenderer, software::RgbaImage};
use tr_sim::{
    catalog::GameCatalog,
    npc::{Npc, vanilla_template},
    recipes::VanillaRecipeBook,
    session::GameSession,
    worldgen::{EvilKind, WorldGenConfig, WorldSize, generate_world},
};
use tr_ui::{MapMode, Touch};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

#[derive(Clone, Debug)]
pub struct PlayConfig {
    pub content_dir: PathBuf,
    pub world_path: Option<PathBuf>,
    pub catalog_path: Option<PathBuf>,
    pub recipes_path: Option<PathBuf>,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub zoom: f32,
}

impl PlayConfig {
    pub fn new(content_dir: PathBuf) -> Self {
        Self {
            content_dir,
            world_path: None,
            catalog_path: None,
            recipes_path: None,
            title: "Terraria Rust".into(),
            width: 1280,
            height: 720,
            zoom: 2.0,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.content_dir.as_os_str().is_empty() {
            return Err("missing --content-dir".into());
        }
        if self.width == 0 || self.height == 0 || !self.zoom.is_finite() || self.zoom <= 0. {
            return Err("width, height and zoom must be finite and positive".into());
        }
        if u64::from(self.width) * u64::from(self.height) > 64 * 1024 * 1024 {
            return Err("viewport exceeds 64 megapixels".into());
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn generated_session(seed: u64) -> (GameSession, WorldHeader) {
    // Keep the transient world small enough to generate during mobile startup.
    let size = WorldSize::Custom {
        width: 1024,
        height: 512,
    };
    let world = generate_world(WorldGenConfig::new(seed, size, EvilKind::Corruption));
    let width = world.tiles.width() as i32;
    let height = world.tiles.height() as i32;
    let header = WorldHeader {
        name: "New world".into(),
        seed: seed.to_string(),
        width,
        height,
        right: width * 16,
        bottom: height * 16,
        spawn: [world.spawn.x, world.spawn.y],
        surface: world.surface_y.into(),
        rock_layer: world.rock_y.into(),
        daytime: true,
        ..Default::default()
    };
    (GameSession::from_generated(world), header)
}

struct PlaySession {
    driver: GameDriver,
    header: WorldHeader,
    cache: TextureCache,
    compiler: GpuSceneCompiler,
    ui: PlayUi,
}

impl PlaySession {
    fn load(config: &PlayConfig) -> Result<Self, String> {
        config.validate()?;
        if !config.content_dir.join("Images").is_dir() {
            return Err(format!(
                "missing Images directory under {}",
                config.content_dir.display()
            ));
        }
        let catalog = config
            .catalog_path
            .as_deref()
            .map(|path| {
                GameCatalog::from_bytes(&read(path)?)
                    .map_err(|e| format!("{}: {e}", path.display()))
            })
            .transpose()?;
        let (mut session, header) = if let Some(path) = &config.world_path {
            let world =
                World::decode(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut session = world_to_session(&world, catalog)?;
            if !session.world.in_bounds(session.player.spawn) {
                return Err("spawn outside world".into());
            }
            for npc in &world.npcs.town {
                let Some(id) = u16::try_from(npc.id)
                    .ok()
                    .and_then(|id| NpcId::new(id).ok())
                else {
                    continue;
                };
                let [x, y] = npc.position;
                if x.is_finite() && y.is_finite() {
                    let mut template = vanilla_template(id);
                    template.friendly = true;
                    session.npcs.spawn(Npc::new(template, Vec2::new(x, y)));
                }
            }
            (session, world.header)
        } else {
            let seed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            let (mut session, header) = generated_session(seed);
            if let Some(catalog) = catalog {
                session.set_catalog(catalog);
            }
            (session, header)
        };
        if let Some(path) = &config.recipes_path {
            let book = VanillaRecipeBook::decode_binary(&read(path)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            session.load_vanilla_recipe_book(&book);
        }
        let mut driver =
            GameDriver::with_viewport(session, Rect::new(0, 0, config.width, config.height));
        driver.set_zoom(config.zoom);
        load_bindings(&mut driver, &config.content_dir);
        Ok(Self {
            ui: PlayUi::new(&driver.session),
            driver,
            header,
            compiler: GpuSceneCompiler::new(),
            cache: TextureCache::new(&config.content_dir),
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.driver
            .set_viewport(Rect::new(0, 0, size.width, size.height));
        self.driver
            .touch
            .set_layout(touch_layout(self.driver.viewport));
        self.driver.ui.touch = self.driver.touch.clone();
    }

    fn compile(&mut self) -> std::io::Result<CompiledFrame> {
        let session = &self.driver.session;
        let clock = &session.events;
        self.header.time = clock.time;
        self.header.daytime = clock.day_time;
        self.header.blood_moon = clock.blood_moon;
        self.header.eclipse = clock.solar_eclipse;
        self.header.moon_phase = clock.moon_phase.index().into();
        let camera = self.driver.camera;
        let mut scene = EntityScene::from_session(session);
        let player = &mut scene.players[0];
        player.facing_right = self.driver.effective_facing_right();
        let body = &session.player.body;
        player.leg_frame = if !body.on_ground {
            5
        } else if body.velocity.x.abs() > 0.05 {
            6 + ((session.tick / 5) % 14) as u8
        } else {
            0
        };
        player.body_frame = player.leg_frame;
        if self.driver.ui.inventory.open {
            scene.hud = None;
        }
        self.compiler.compile_frame(
            &session.world,
            &self.header,
            camera,
            self.driver.viewport,
            &mut self.cache,
            Some(&scene),
        )
    }
}

#[derive(Default)]
struct Input {
    desktop: RawDesktopInput,
    wheel: f64,
    contacts: BTreeMap<u64, Vec2>,
    // A tap can begin and end between ticks. Keep its initial sample until
    // one update has seen it, followed by an empty release frame.
    taps: BTreeMap<u64, Vec2>,
    mobile: bool,
    touch_active: bool,
    ui_contacts: BTreeMap<u64, (Vec2, Instant)>,
}

impl Input {
    fn key(&mut self, key: KeyCode, down: bool) {
        use KeyCode::*;
        let raw = &mut self.desktop;
        match key {
            KeyA => raw.move_left = down,
            KeyD => raw.move_right = down,
            KeyW => raw.move_up = down,
            KeyS => raw.move_down = down,
            Space => {
                raw.jump_held = down;
                raw.jump_just_pressed |= down;
            }
            _ if !down => {}
            KeyE => raw.toggle_inventory = true,
            KeyH => raw.quick_heal = true,
            KeyM => raw.toggle_map = true,
            Escape => raw.toggle_pause = true,
            _ => {
                const DIGITS: [KeyCode; 10] = [
                    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
                ];
                if let Some(i) = DIGITS.iter().position(|code| *code == key) {
                    raw.hotbar_key = Some(i as u8);
                }
            }
        }
    }

    fn mouse(&mut self, button: MouseButton, down: bool, game: &mut PlaySession) {
        self.touch_active = false;
        if down
            && matches!(button, MouseButton::Left | MouseButton::Right)
            && game.ui.click(
                &mut game.driver,
                self.desktop.cursor_screen,
                button == MouseButton::Right,
            )
        {
            self.desktop.primary_held = false;
            return;
        }
        match button {
            MouseButton::Left => {
                self.desktop.primary_held = down;
                self.desktop.primary_just_pressed |= down;
            }
            MouseButton::Right => self.desktop.secondary_just_pressed |= down,
            _ => {}
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta, driver: &mut GameDriver) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
        if driver.ui.inventory.open && !driver.paused {
            driver
                .ui
                .inventory
                .scroll_recipes((self.wheel as i32).saturating_neg());
        } else if !driver.paused
            && !matches!(driver.ui.map.mode, MapMode::Overlay | MapMode::Fullscreen)
        {
            self.desktop.scroll_delta = self.desktop.scroll_delta.saturating_add(self.wheel as i32);
        }
        self.wheel = self.wheel.fract();
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, pos: Vec2, game: &mut PlaySession) {
        self.touch_active = true;
        let driver = &mut game.driver;
        if phase == TouchPhase::Started {
            let layout = driver.touch.layout();
            let control =
                layout.hit_test_button(pos).is_some() || layout.hit_test_stick(pos).is_some();
            if driver.paused
                || (!control
                    && (driver.ui.inventory.open
                        || matches!(driver.ui.map.mode, MapMode::Overlay | MapMode::Fullscreen)))
            {
                self.ui_contacts.insert(id, (pos, Instant::now()));
            }
        }
        // Keep a UI gesture captured until release, even across a stick.
        if let Some(&(start, time)) = self.ui_contacts.get(&id) {
            self.desktop.cursor_screen = pos;
            if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended) {
                self.ui_contacts.remove(&id);
                if phase == TouchPhase::Ended {
                    let pitch = (driver.viewport.height as f32 / 16.).clamp(12., 56.);
                    let delta = start - pos;
                    if delta.length_squared() < (pitch * 0.6).powi(2) {
                        game.ui
                            .click(driver, start, time.elapsed() >= Duration::from_millis(450));
                    } else if driver.ui.inventory.open && !driver.paused {
                        driver
                            .ui
                            .inventory
                            .scroll_recipes((delta.x / pitch).round() as i32);
                    }
                }
            }
            return;
        }
        match phase {
            TouchPhase::Started => {
                self.contacts.insert(id, pos);
                self.taps.insert(id, pos);
            }
            TouchPhase::Moved => {
                self.contacts.insert(id, pos);
            }
            TouchPhase::Ended => {
                self.contacts.remove(&id);
            }
            TouchPhase::Cancelled => {
                self.contacts.remove(&id);
                self.taps.remove(&id);
            }
        }
    }

    fn frame(&mut self, viewport: Rect) -> FrameControl {
        if self.mobile || !self.contacts.is_empty() || !self.taps.is_empty() {
            let mut samples = std::mem::take(&mut self.taps);
            samples.extend(&self.contacts);
            self.mobile = !samples.is_empty();
            return FrameControl::Mobile {
                touches: samples
                    .into_iter()
                    .map(|(id, position)| Touch { id, position })
                    .collect(),
                viewport,
            };
        }
        let raw = self.desktop;
        self.desktop = RawDesktopInput {
            move_left: raw.move_left,
            move_right: raw.move_right,
            move_up: raw.move_up,
            move_down: raw.move_down,
            jump_held: raw.jump_held,
            primary_held: raw.primary_held,
            cursor_screen: raw.cursor_screen,
            ..Default::default()
        };
        FrameControl::Desktop(raw)
    }
}

struct Display {
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    device: wgpu::Device,
    config: wgpu::SurfaceConfiguration,
    renderer: WgpuRenderer,
    overlay: Option<RgbaImage>,
}

impl Display {
    async fn new(window: Arc<Window>, backends: wgpu::Backends) -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|e| e.to_string())?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("2D renderer"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or("unsupported surface")?;
        // Sprite tints and light multipliers use display-space RGB, as does
        // the software compositor. Prefer a matching UNORM swapchain.
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
        {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        let info = adapter.get_info();
        eprintln!("GPU {:?} ({})", info.backend, info.name);
        let renderer = WgpuRenderer::new(device.clone(), queue, config.format);
        Ok(Self {
            surface,
            window,
            device,
            config,
            renderer,
            overlay: None,
        })
    }

    fn open(window: Arc<Window>) -> Result<Self, String> {
        if let Some(backends) = wgpu::Backends::from_env() {
            return pollster::block_on(Self::new(window, backends));
        }
        pollster::block_on(Self::new(window.clone(), wgpu::Backends::PRIMARY)).or_else(|primary| {
            pollster::block_on(Self::new(window, wgpu::Backends::GL))
                .map_err(|gl| format!("primary GPU backend failed ({primary}), GL failed ({gl})"))
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.config.width = size.width;
        self.config.height = size.height;
        if self.drawable() {
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn drawable(&self) -> bool {
        self.config.width > 0 && self.config.height > 0
    }

    fn present(
        &mut self,
        game: &mut PlaySession,
        mobile: bool,
        pointer: Vec2,
    ) -> Result<(), String> {
        let compiled = game
            .compile()
            .map_err(|e| format!("compiling scene: {e}"))?;
        let output = match self.surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(e) => return Err(format!("acquiring frame: {e}")),
        };
        let view = output.texture.create_view(&Default::default());
        self.renderer
            .present_compiled_frame(&view, &compiled, &mut game.compiler.atlas);
        let driver = &mut game.driver;
        let changed = game.ui.update(driver, mobile, pointer);
        if driver.paused || driver.ui.inventory.open || driver.ui.map.is_visible() || mobile {
            if changed || self.overlay.is_none() {
                let v = driver.viewport;
                let overlay = self
                    .overlay
                    .get_or_insert_with(|| RgbaImage::new(v.width, v.height));
                if overlay.bounds() != v {
                    *overlay = RgbaImage::new(v.width, v.height);
                } else {
                    overlay.pixels.fill(0);
                }
                render_full_ui(overlay, &mut game.cache, &game.ui.scene(driver))
                    .map_err(|e| format!("drawing UI: {e}"))?;
                self.renderer.present_rgba_overlay(&view, overlay);
            } else {
                self.renderer.redraw_rgba_overlay(&view);
            }
        }
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}

pub struct TerrariaApp {
    config: PlayConfig,
    game: PlaySession,
    display: Option<Display>,
    input: Input,
    last_step: Instant,
    audio: Option<LiveAudioOutput>,
    error: Option<String>,
}

impl TerrariaApp {
    pub fn new(config: PlayConfig) -> Result<Self, String> {
        let game = PlaySession::load(&config)?;
        let now = Instant::now();
        Ok(Self {
            config,
            game,
            display: None,
            input: Input::default(),
            last_step: now,
            audio: None,
            error: None,
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(display) = &mut self.display {
            display.resize(size);
            if display.drawable() {
                self.game.resize(size);
                self.last_step = Instant::now();
                display.window.request_redraw();
            }
        }
    }

    fn release_input(&mut self) {
        self.input = Input::default();
        self.game.driver.touch.update(&[]);
        self.game.driver.ui.touch = self.game.driver.touch.clone();
    }

    fn redraw(&mut self) -> Result<(), String> {
        let Some(display) = self.display.as_mut().filter(|d| d.drawable()) else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last_step).as_secs_f32();
        let driver = &mut self.game.driver;
        // OS redraws (especially a resize) can arrive before a simulation
        // tick. Do not consume a press until the driver can act on it.
        if dt + driver.accumulator >= FIXED_DT {
            driver.step_frame(dt, self.input.frame(driver.viewport));
            self.last_step = now;
        }
        // The UI state has already applied toggle intents in step_frame.
        driver.ui.take_commands();
        display.present(
            &mut self.game,
            cfg!(target_os = "android") || self.input.touch_active,
            self.input.desktop.cursor_screen,
        )
    }

    fn fail(&mut self, events: &ActiveEventLoop, message: String) {
        self.error = Some(message);
        events.exit();
    }
}

impl ApplicationHandler for TerrariaApp {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(&self.config.title)
            .with_inner_size(PhysicalSize::new(self.config.width, self.config.height));
        let display = events
            .create_window(attributes)
            .map_err(|e| e.to_string())
            .and_then(|window| Display::open(Arc::new(window)));
        match display {
            Ok(display) => {
                let size = display.window.inner_size();
                self.audio = LiveAudioOutput::try_start(self.game.driver.audio.clone())
                    .map_err(|error| eprintln!("Audio unavailable, continuing silently: {error}"))
                    .ok();
                self.display = Some(display);
                self.resize(size);
            }
            Err(e) => self.fail(events, e),
        }
    }

    fn suspended(&mut self, _events: &ActiveEventLoop) {
        // Android invalidates the native window as soon as this callback returns.
        self.display = None;
        self.audio = None;
        self.release_input();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.display.as_ref().is_none_or(|d| d.window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => events.exit(),
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::Focused(false) => self.release_input(),
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.input.touch_active = false;
                    self.input.key(code, event.state.is_pressed());
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.desktop.cursor_screen = Vec2::new(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.input.mouse(button, state.is_pressed(), &mut self.game)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.input.scroll(delta, &mut self.game.driver)
            }
            WindowEvent::Touch(touch) => self.input.touch(
                touch.id,
                touch.phase,
                Vec2::new(touch.location.x as f32, touch.location.y as f32),
                &mut self.game,
            ),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw() {
                    self.fail(events, e);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(display) = self.display.as_ref().filter(|d| d.drawable()) else {
            events.set_control_flow(ControlFlow::Wait);
            return;
        };
        // FIFO presentation follows the display refresh rate. Keep simulation
        // fixed at 60 Hz, including on high-refresh displays.
        display.window.request_redraw();
        events.set_control_flow(ControlFlow::Poll);
    }
}

fn run(event_loop: EventLoop<()>, config: PlayConfig) -> Result<(), String> {
    let mut app = TerrariaApp::new(config)?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop(config: PlayConfig) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    run(event_loop, config)
}

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let Some(root) = [app.external_data_path(), app.internal_data_path()]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("Content/Images").is_dir())
    else {
        eprintln!("Missing Content/Images in app-private external or internal storage");
        return;
    };
    let mut config = PlayConfig::new(root.join("Content"));
    for (name, slot) in [
        ("world.wld", &mut config.world_path),
        ("catalog.trcat", &mut config.catalog_path),
        ("recipes.trrec", &mut config.recipes_path),
    ] {
        let path = root.join(name);
        if path.is_file() {
            *slot = Some(path);
        }
    }
    let result = EventLoop::builder()
        .with_android_app(app)
        .build()
        .map_err(|e| e.to_string())
        .and_then(|events| run(events, config));
    if let Err(e) = result {
        eprintln!("tr-app: {e}");
    }
}
