//! Mobile touch layout and gesture translation.
//!
//! [`TouchState::update`] diffs the active contacts reported by the platform
//! each frame and produces an [`InputFrame`]. Controls are configured as two
//! virtual sticks plus a list of buttons in viewport pixels; layout edit mode
//! turns the same contacts into drag gestures for repositioning controls.

use std::collections::BTreeMap;

use tr_core::Vec2;

/// A contact in viewport pixels, after platform coordinate conversion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub position: Vec2,
}

/// Smallest button radius accepted by layout editing.
pub const MIN_BUTTON_RADIUS: f32 = 12.0;
/// Largest button radius accepted by layout editing.
pub const MAX_BUTTON_RADIUS: f32 = 96.0;
/// Smallest virtual stick radius accepted by layout editing.
pub const MIN_STICK_RADIUS: f32 = 32.0;
/// Largest virtual stick radius accepted by layout editing.
pub const MAX_STICK_RADIUS: f32 = 240.0;
/// Default radius of a touch button.
pub const DEFAULT_BUTTON_RADIUS: f32 = 22.0;
/// Default opacity of touch controls.
pub const DEFAULT_LAYOUT_OPACITY: f32 = 0.7;

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn finite_vec(value: Vec2, fallback: Vec2) -> Vec2 {
    Vec2::new(
        finite_or(value.x, fallback.x),
        finite_or(value.y, fallback.y),
    )
}

fn vec_len(value: Vec2) -> f32 {
    (value.x * value.x + value.y * value.y).sqrt()
}

/// The virtual stick whose contact region contains a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StickKind {
    /// Left stick: movement, swipe-up jump, and swipe-down drop-through.
    Move,
    /// Right stick: aiming and auto-fire.
    Aim,
}

/// Actions that can be bound to touch buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ButtonAction {
    Jump,
    Grapple,
    QuickHeal,
    QuickMana,
    QuickBuff,
    Mount,
    Interact,
    SmartCursor,
    Inventory,
    Map,
    ZoomIn,
    ZoomOut,
}

impl ButtonAction {
    /// Number of bindable touch actions.
    pub const COUNT: usize = 12;

    /// Every action in stable index order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Jump,
        Self::Grapple,
        Self::QuickHeal,
        Self::QuickMana,
        Self::QuickBuff,
        Self::Mount,
        Self::Interact,
        Self::SmartCursor,
        Self::Inventory,
        Self::Map,
        Self::ZoomIn,
        Self::ZoomOut,
    ];

    /// Zero-based index into per-action state arrays.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Recover an action from its stable index.
    pub const fn from_index(index: usize) -> Option<Self> {
        if index < Self::COUNT {
            Some(Self::ALL[index])
        } else {
            None
        }
    }
}

/// Edge and hold state of one touch button for a single frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
    /// True only on the frame the button becomes held.
    pub pressed: bool,
    /// True while at least one contact holds the button.
    pub held: bool,
    /// True only on the frame the last contact releases the button.
    pub released: bool,
}

/// Geometry and gesture thresholds for a virtual stick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StickConfig {
    /// Center in viewport pixels.
    pub center: Vec2,
    /// Capture and full-deflection radius in pixels.
    pub radius: f32,
    /// Radial deadzone in pixels.
    pub deadzone: f32,
    /// Upward swipe distance in pixels that triggers a jump edge.
    pub swipe_up_threshold: f32,
    /// Downward swipe distance in pixels that triggers drop-through.
    pub swipe_down_threshold: f32,
    /// Normalized deflection after which the right stick auto-fires.
    pub auto_fire_threshold: f32,
}

impl StickConfig {
    /// Construct a stick with default gesture thresholds.
    pub const fn new(center: Vec2, radius: f32) -> Self {
        Self {
            center,
            radius,
            deadzone: 16.0,
            swipe_up_threshold: 70.0,
            swipe_down_threshold: 70.0,
            auto_fire_threshold: 0.75,
        }
    }

    /// Clamp invalid or extreme geometry in place.
    pub fn sanitize(&mut self) {
        self.center = finite_vec(self.center, Vec2::ZERO);
        self.radius = finite_or(self.radius, 100.0).clamp(MIN_STICK_RADIUS, MAX_STICK_RADIUS);
        self.deadzone = finite_or(self.deadzone, 0.0).clamp(0.0, self.radius);
        self.swipe_up_threshold = finite_or(self.swipe_up_threshold, 70.0).max(0.0);
        self.swipe_down_threshold = finite_or(self.swipe_down_threshold, 70.0).max(0.0);
        self.auto_fire_threshold = finite_or(self.auto_fire_threshold, 0.75).clamp(0.0, 1.0);
    }

    fn effective_radius(&self) -> f32 {
        finite_or(self.radius, 100.0).clamp(MIN_STICK_RADIUS, MAX_STICK_RADIUS)
    }

    fn effective_deadzone(&self) -> f32 {
        finite_or(self.deadzone, 0.0).clamp(0.0, self.effective_radius())
    }

    /// Whether a viewport point lies inside this stick's capture radius.
    pub fn contains(&self, position: Vec2) -> bool {
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        let center = finite_vec(self.center, Vec2::ZERO);
        let delta = position - center;
        let radius = self.effective_radius();
        delta.length_squared() <= radius * radius
    }

    /// Convert a viewport point into a radially normalized direction.
    ///
    /// Points inside the deadzone map to zero. Beyond it, the magnitude grows
    /// linearly from zero at the deadzone edge to one at the stick radius and
    /// then saturates at one.
    pub fn axis(&self, position: Vec2) -> Vec2 {
        if !position.x.is_finite() || !position.y.is_finite() {
            return Vec2::ZERO;
        }
        let center = finite_vec(self.center, Vec2::ZERO);
        let delta = position - center;
        let len = vec_len(delta);
        let radius = self.effective_radius();
        let deadzone = self.effective_deadzone();
        if !len.is_finite() || len <= deadzone {
            return Vec2::ZERO;
        }
        let span = (radius - deadzone).max(f32::EPSILON);
        let magnitude = ((len - deadzone) / span).clamp(0.0, 1.0);
        let inv_len = 1.0 / len;
        Vec2::new(delta.x * inv_len * magnitude, delta.y * inv_len * magnitude)
    }

    /// Magnitude of [`StickConfig::axis`] in the range `0..=1`.
    pub fn deflection(&self, position: Vec2) -> f32 {
        vec_len(self.axis(position))
    }

    /// Whether the right-stick auto-fire threshold is crossed.
    pub fn auto_fire(&self, position: Vec2) -> bool {
        let threshold = finite_or(self.auto_fire_threshold, 0.75).clamp(0.0, 1.0);
        let deflection = self.deflection(position);
        deflection > 0.0 && deflection >= threshold
    }
}

/// Position and size of one touch button in viewport pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonConfig {
    /// Action triggered by the button.
    pub action: ButtonAction,
    /// Center in viewport pixels.
    pub center: Vec2,
    /// Hit radius in pixels.
    pub radius: f32,
}

impl ButtonConfig {
    /// Construct a button with the default radius.
    pub const fn new(action: ButtonAction, center: Vec2) -> Self {
        Self {
            action,
            center,
            radius: DEFAULT_BUTTON_RADIUS,
        }
    }

    /// Clamp invalid geometry in place.
    pub fn sanitize(&mut self) {
        self.center = finite_vec(self.center, Vec2::ZERO);
        self.radius = finite_or(self.radius, DEFAULT_BUTTON_RADIUS)
            .clamp(MIN_BUTTON_RADIUS, MAX_BUTTON_RADIUS);
    }

    fn effective_radius(&self) -> f32 {
        finite_or(self.radius, DEFAULT_BUTTON_RADIUS).clamp(MIN_BUTTON_RADIUS, MAX_BUTTON_RADIUS)
    }

    /// Whether a viewport point hits this button.
    pub fn contains(&self, position: Vec2) -> bool {
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        let center = finite_vec(self.center, Vec2::ZERO);
        let radius = self.effective_radius();
        let delta = position - center;
        delta.length_squared() <= radius * radius
    }
}

/// A complete customizable touch control layout.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlLayout {
    /// Left stick used for movement and vertical swipes.
    pub move_stick: StickConfig,
    /// Right stick used for aiming and auto-fire.
    pub aim_stick: StickConfig,
    /// Button list. Later entries win hit tests when buttons overlap.
    pub buttons: Vec<ButtonConfig>,
    /// Overlay opacity in `0..=1`.
    pub opacity: f32,
}

impl Default for ControlLayout {
    fn default() -> Self {
        let move_stick = StickConfig::new(Vec2::new(110.0, 330.0), 90.0);
        let aim_stick = StickConfig::new(Vec2::new(680.0, 330.0), 90.0);
        let buttons = vec![
            ButtonConfig::new(ButtonAction::Inventory, Vec2::new(100.0, 60.0)),
            ButtonConfig::new(ButtonAction::Map, Vec2::new(200.0, 60.0)),
            ButtonConfig::new(ButtonAction::QuickBuff, Vec2::new(300.0, 60.0)),
            ButtonConfig::new(ButtonAction::QuickMana, Vec2::new(400.0, 60.0)),
            ButtonConfig::new(ButtonAction::QuickHeal, Vec2::new(500.0, 60.0)),
            ButtonConfig::new(ButtonAction::Grapple, Vec2::new(600.0, 100.0)),
            ButtonConfig::new(ButtonAction::ZoomOut, Vec2::new(760.0, 80.0)),
            ButtonConfig::new(ButtonAction::ZoomIn, Vec2::new(760.0, 140.0)),
            ButtonConfig::new(ButtonAction::Jump, Vec2::new(700.0, 170.0)),
            ButtonConfig::new(ButtonAction::Mount, Vec2::new(580.0, 180.0)),
            ButtonConfig::new(ButtonAction::Interact, Vec2::new(490.0, 210.0)),
            ButtonConfig::new(ButtonAction::SmartCursor, Vec2::new(380.0, 380.0)),
        ];
        Self {
            move_stick,
            aim_stick,
            buttons,
            opacity: DEFAULT_LAYOUT_OPACITY,
        }
    }
}

impl ControlLayout {
    /// Clamp geometry, thresholds, and opacity into valid ranges.
    pub fn sanitize(&mut self) {
        self.move_stick.sanitize();
        self.aim_stick.sanitize();
        for button in &mut self.buttons {
            button.sanitize();
        }
        self.opacity = finite_or(self.opacity, DEFAULT_LAYOUT_OPACITY).clamp(0.0, 1.0);
    }

    /// Restore the default mobile layout preset.
    pub fn reset_preset(&mut self) {
        *self = Self::default();
    }

    /// Look up a button by action.
    pub fn button(&self, action: ButtonAction) -> Option<&ButtonConfig> {
        self.buttons.iter().find(|button| button.action == action)
    }

    /// Look up a mutable button by action.
    pub fn button_mut(&mut self, action: ButtonAction) -> Option<&mut ButtonConfig> {
        self.buttons
            .iter_mut()
            .find(|button| button.action == action)
    }

    /// Move a bound button. Returns false for an unknown action or non-finite center.
    pub fn move_button(&mut self, action: ButtonAction, center: Vec2) -> bool {
        if !center.x.is_finite() || !center.y.is_finite() {
            return false;
        }
        let Some(button) = self
            .buttons
            .iter_mut()
            .find(|button| button.action == action)
        else {
            return false;
        };
        button.center = center;
        true
    }

    /// Resize a bound button, clamping its radius.
    pub fn resize_button(&mut self, action: ButtonAction, radius: f32) -> bool {
        if !radius.is_finite() {
            return false;
        }
        let Some(button) = self
            .buttons
            .iter_mut()
            .find(|button| button.action == action)
        else {
            return false;
        };
        button.radius = radius.clamp(MIN_BUTTON_RADIUS, MAX_BUTTON_RADIUS);
        true
    }

    /// Move a stick's center. Returns false for a non-finite center.
    pub fn move_stick(&mut self, kind: StickKind, center: Vec2) -> bool {
        if !center.x.is_finite() || !center.y.is_finite() {
            return false;
        }
        match kind {
            StickKind::Move => self.move_stick.center = center,
            StickKind::Aim => self.aim_stick.center = center,
        }
        true
    }

    /// Borrow the configuration of a stick.
    pub fn stick(&self, kind: StickKind) -> &StickConfig {
        match kind {
            StickKind::Move => &self.move_stick,
            StickKind::Aim => &self.aim_stick,
        }
    }

    /// Mutably borrow the configuration of a stick.
    pub fn stick_mut(&mut self, kind: StickKind) -> &mut StickConfig {
        match kind {
            StickKind::Move => &mut self.move_stick,
            StickKind::Aim => &mut self.aim_stick,
        }
    }

    /// Set overlay opacity, clamping to `0..=1`. Non-finite input is ignored.
    pub fn set_opacity(&mut self, opacity: f32) {
        if opacity.is_finite() {
            self.opacity = opacity.clamp(0.0, 1.0);
        }
    }

    /// Find the topmost button hit by a viewport point.
    pub fn hit_test_button(&self, position: Vec2) -> Option<ButtonAction> {
        if !position.x.is_finite() || !position.y.is_finite() {
            return None;
        }
        self.buttons
            .iter()
            .rev()
            .find(|button| button.contains(position))
            .map(|button| button.action)
    }

    /// Find the stick hit by a viewport point. Button hits take priority in
    /// [`TouchState`], so this only tests stick regions.
    pub fn hit_test_stick(&self, position: Vec2) -> Option<StickKind> {
        if self.move_stick.contains(position) {
            Some(StickKind::Move)
        } else if self.aim_stick.contains(position) {
            Some(StickKind::Aim)
        } else {
            None
        }
    }
}

/// Translated gameplay input for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct InputFrame {
    /// Radially normalized left-stick movement in `0..=1` deflection.
    pub movement: Vec2,
    /// Radially normalized right-stick aim in `0..=1` deflection.
    pub aim: Vec2,
    /// True while a contact captures the aim stick.
    pub aim_active: bool,
    /// True when the aim stick passes its auto-fire threshold.
    pub auto_fire: bool,
    /// One-frame edge when the left stick crosses its upward swipe threshold.
    pub swipe_up_jump: bool,
    /// True while the left stick is swiped down past its drop-through threshold.
    pub drop_through: bool,
    /// Per-action button edges and hold state.
    pub buttons: [ButtonState; ButtonAction::COUNT],
    /// Whether layout edit mode produced this frame.
    pub layout_editing: bool,
    /// True on frames where an edit drag moved a control.
    pub layout_changed: bool,
}

impl Default for InputFrame {
    fn default() -> Self {
        Self {
            movement: Vec2::ZERO,
            aim: Vec2::ZERO,
            aim_active: false,
            auto_fire: false,
            swipe_up_jump: false,
            drop_through: false,
            buttons: [ButtonState::default(); ButtonAction::COUNT],
            layout_editing: false,
            layout_changed: false,
        }
    }
}

impl InputFrame {
    /// State of a specific action.
    pub fn button(&self, action: ButtonAction) -> ButtonState {
        self.buttons[action.index()]
    }

    /// Whether an action was pressed this frame.
    pub fn pressed(&self, action: ButtonAction) -> bool {
        self.button(action).pressed
    }

    /// Whether an action is held this frame.
    pub fn held(&self, action: ButtonAction) -> bool {
        self.button(action).held
    }

    /// Whether an action was released this frame.
    pub fn released(&self, action: ButtonAction) -> bool {
        self.button(action).released
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ActivePointer {
    position: Vec2,
    capture: Capture,
}

#[derive(Clone, Debug, PartialEq)]
enum Capture {
    None,
    Stick {
        kind: StickKind,
        swipe_up_latched: bool,
    },
    Button(ButtonAction),
    EditDrag {
        target: EditTarget,
        grab_offset: Vec2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditTarget {
    MoveStick,
    AimStick,
    Button(ButtonAction),
}

/// Tracks active contacts, gestures, and layout editing for mobile controls.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchState {
    layout: ControlLayout,
    editing_layout: bool,
    active: BTreeMap<u64, ActivePointer>,
    previous_button_held: [bool; ButtonAction::COUNT],
}

impl Default for TouchState {
    fn default() -> Self {
        Self::new()
    }
}

impl TouchState {
    /// Create a touch state using the default layout preset.
    pub fn new() -> Self {
        Self {
            layout: ControlLayout::default(),
            editing_layout: false,
            active: BTreeMap::new(),
            previous_button_held: [false; ButtonAction::COUNT],
        }
    }

    /// Create a touch state with a customized layout.
    pub fn with_layout(mut layout: ControlLayout) -> Self {
        layout.sanitize();
        Self {
            layout,
            editing_layout: false,
            active: BTreeMap::new(),
            previous_button_held: [false; ButtonAction::COUNT],
        }
    }

    /// Borrow the current layout.
    pub fn layout(&self) -> &ControlLayout {
        &self.layout
    }

    /// Mutably borrow the current layout for customization.
    pub fn layout_mut(&mut self) -> &mut ControlLayout {
        &mut self.layout
    }

    /// Replace the layout, sanitizing it and cancelling active gestures.
    pub fn set_layout(&mut self, mut layout: ControlLayout) {
        layout.sanitize();
        self.layout = layout;
        self.reset_captures();
    }

    /// Whether layout edit mode is active.
    pub fn editing_layout(&self) -> bool {
        self.editing_layout
    }

    /// Enter or leave layout edit mode. Captured contacts are cancelled.
    pub fn set_layout_editing(&mut self, editing: bool) {
        if self.editing_layout != editing {
            self.editing_layout = editing;
            self.reset_captures();
        }
    }

    /// Enter layout edit mode.
    pub fn begin_layout_edit(&mut self) {
        self.set_layout_editing(true);
    }

    /// Leave layout edit mode.
    pub fn end_layout_edit(&mut self) {
        self.set_layout_editing(false);
    }

    /// Resize a button, clamping its radius to the supported range.
    pub fn resize_button(&mut self, action: ButtonAction, radius: f32) -> bool {
        self.layout.resize_button(action, radius)
    }

    /// Set layout opacity, clamping to `0..=1`.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.layout.set_opacity(opacity);
    }

    /// Restore the default layout preset and cancel active gestures.
    pub fn reset_layout_preset(&mut self) {
        self.layout = ControlLayout::default();
        self.reset_captures();
    }

    /// Currently tracked pointer identifiers in ascending order.
    pub fn active_pointer_ids(&self) -> Vec<u64> {
        self.active.keys().copied().collect()
    }

    /// Whether a pointer identifier is currently tracked.
    pub fn is_pointer_active(&self, id: u64) -> bool {
        self.active.contains_key(&id)
    }

    /// Last reported viewport position for an active pointer.
    pub fn pointer_position(&self, id: u64) -> Option<Vec2> {
        self.active.get(&id).map(|pointer| pointer.position)
    }

    fn reset_captures(&mut self) {
        for pointer in self.active.values_mut() {
            pointer.capture = Capture::None;
        }
        self.previous_button_held = [false; ButtonAction::COUNT];
    }

    fn new_capture(&self, position: Vec2, editing: bool) -> Capture {
        if editing {
            if let Some(action) = self.layout.hit_test_button(position) {
                let offset = self
                    .layout
                    .button(action)
                    .map_or(Vec2::ZERO, |button| button.center - position);
                return Capture::EditDrag {
                    target: EditTarget::Button(action),
                    grab_offset: offset,
                };
            }
            if let Some(kind) = self.layout.hit_test_stick(position) {
                let offset = self.layout.stick(kind).center - position;
                let target = match kind {
                    StickKind::Move => EditTarget::MoveStick,
                    StickKind::Aim => EditTarget::AimStick,
                };
                return Capture::EditDrag {
                    target,
                    grab_offset: offset,
                };
            }
            return Capture::None;
        }

        if let Some(action) = self.layout.hit_test_button(position) {
            return Capture::Button(action);
        }
        if let Some(kind) = self.layout.hit_test_stick(position) {
            let occupied = self.active.values().any(|pointer| {
                matches!(
                    pointer.capture,
                    Capture::Stick { kind: captured, .. } if captured == kind
                )
            });
            if !occupied {
                return Capture::Stick {
                    kind,
                    swipe_up_latched: false,
                };
            }
        }
        Capture::None
    }

    /// Diff the active contacts against the previous frame and translate them
    /// into an [`InputFrame`].
    pub fn update(&mut self, touches: &[Touch]) -> InputFrame {
        let mut current: BTreeMap<u64, Vec2> = BTreeMap::new();
        for touch in touches {
            if touch.position.x.is_finite() && touch.position.y.is_finite() {
                current.insert(touch.id, touch.position);
            }
        }

        let lifted: Vec<u64> = self
            .active
            .keys()
            .filter(|id| !current.contains_key(id))
            .copied()
            .collect();
        for id in lifted {
            self.active.remove(&id);
        }

        let editing = self.editing_layout;
        for (&id, &position) in &current {
            if self.active.contains_key(&id) {
                if let Some(pointer) = self.active.get_mut(&id) {
                    pointer.position = position;
                }
            } else {
                let capture = self.new_capture(position, editing);
                self.active.insert(id, ActivePointer { position, capture });
            }
        }

        let mut edit_updates = Vec::new();
        for pointer in self.active.values() {
            if let Capture::EditDrag {
                target,
                grab_offset,
            } = pointer.capture
            {
                edit_updates.push((target, pointer.position + grab_offset));
            }
        }
        let mut layout_changed = false;
        for (target, center) in edit_updates {
            if !center.x.is_finite() || !center.y.is_finite() {
                continue;
            }
            let old_center = match target {
                EditTarget::MoveStick => self.layout.move_stick.center,
                EditTarget::AimStick => self.layout.aim_stick.center,
                EditTarget::Button(action) => self
                    .layout
                    .button(action)
                    .map_or(Vec2::ZERO, |button| button.center),
            };
            if old_center != center {
                let moved = match target {
                    EditTarget::MoveStick => self.layout.move_stick(StickKind::Move, center),
                    EditTarget::AimStick => self.layout.move_stick(StickKind::Aim, center),
                    EditTarget::Button(action) => self.layout.move_button(action, center),
                };
                layout_changed |= moved;
            }
        }

        let mut frame = InputFrame {
            layout_editing: editing,
            layout_changed,
            ..InputFrame::default()
        };
        let mut button_held = [false; ButtonAction::COUNT];

        {
            let layout = &self.layout;
            let active = &mut self.active;
            for pointer in active.values_mut() {
                match &mut pointer.capture {
                    Capture::Stick {
                        kind,
                        swipe_up_latched,
                    } => {
                        if editing {
                            continue;
                        }
                        match kind {
                            StickKind::Move => {
                                let cfg = &layout.move_stick;
                                frame.movement = cfg.axis(pointer.position);
                                let center = finite_vec(cfg.center, Vec2::ZERO);
                                let delta_y = pointer.position.y - center.y;
                                let up_threshold = finite_or(cfg.swipe_up_threshold, 70.0).max(0.0);
                                if delta_y <= -up_threshold {
                                    if !*swipe_up_latched {
                                        *swipe_up_latched = true;
                                        frame.swipe_up_jump = true;
                                    }
                                } else if delta_y > -up_threshold * 0.5 {
                                    *swipe_up_latched = false;
                                }
                                let down_threshold =
                                    finite_or(cfg.swipe_down_threshold, 70.0).max(0.0);
                                if delta_y >= down_threshold {
                                    frame.drop_through = true;
                                }
                            }
                            StickKind::Aim => {
                                let cfg = &layout.aim_stick;
                                frame.aim = cfg.axis(pointer.position);
                                frame.aim_active = true;
                                frame.auto_fire = cfg.auto_fire(pointer.position);
                            }
                        }
                    }
                    Capture::Button(action) => {
                        if !editing {
                            button_held[action.index()] = true;
                        }
                    }
                    Capture::None | Capture::EditDrag { .. } => {}
                }
            }
        }

        for index in 0..ButtonAction::COUNT {
            let held = button_held[index] && !editing;
            let was_held = self.previous_button_held[index];
            frame.buttons[index] = ButtonState {
                pressed: held && !was_held,
                held,
                released: !held && was_held,
            };
            self.previous_button_held[index] = held;
        }

        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u64, x: f32, y: f32) -> Touch {
        Touch {
            id,
            position: Vec2::new(x, y),
        }
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_vec_close(actual: Vec2, expected: Vec2) {
        assert_close(actual.x, expected.x);
        assert_close(actual.y, expected.y);
    }

    #[test]
    fn default_layout_binds_every_action_once() {
        let layout = ControlLayout::default();
        assert_eq!(layout.buttons.len(), ButtonAction::COUNT);
        for action in ButtonAction::ALL {
            assert!(layout.button(action).is_some(), "missing {action:?}");
            assert_eq!(ButtonAction::from_index(action.index()), Some(action));
        }
    }

    #[test]
    fn deadzone_and_radial_normalization() {
        let stick = StickConfig::new(Vec2::new(100.0, 100.0), 100.0);
        let mut config = stick;
        config.deadzone = 20.0;

        // Inside deadzone is always zero.
        assert_eq!(config.axis(Vec2::new(100.0, 100.0)), Vec2::ZERO);
        assert_eq!(config.axis(Vec2::new(115.0, 100.0)), Vec2::ZERO);
        assert_eq!(config.axis(Vec2::new(100.0, 80.0)), Vec2::ZERO);

        // Halfway between deadzone and radius gives magnitude 0.5.
        let east = config.axis(Vec2::new(160.0, 100.0));
        assert_vec_close(east, Vec2::new(0.5, 0.0));
        assert_close(config.deflection(Vec2::new(160.0, 100.0)), 0.5);

        // At radius gives unit magnitude; beyond radius saturates at one.
        assert_vec_close(config.axis(Vec2::new(200.0, 100.0)), Vec2::new(1.0, 0.0));
        assert_vec_close(config.axis(Vec2::new(500.0, 100.0)), Vec2::new(1.0, 0.0));

        // Diagonal direction is preserved and normalized radially.
        let offset = 60.0 * std::f32::consts::FRAC_1_SQRT_2;
        let diag = config.axis(Vec2::new(100.0 + offset, 100.0 - offset));
        let expected_scale = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert_vec_close(diag, Vec2::new(expected_scale, -expected_scale));
    }

    #[test]
    fn multi_touch_drives_sticks_independently() {
        let mut state = TouchState::new();
        let frame = state.update(&[touch(1, 110.0, 330.0), touch(2, 680.0, 330.0)]);
        assert_eq!(frame.movement, Vec2::ZERO);
        assert!(frame.aim_active);
        assert_eq!(state.active_pointer_ids(), vec![1, 2]);

        // Push left stick fully right and aim stick up.
        let frame = state.update(&[touch(1, 200.0, 330.0), touch(2, 680.0, 240.0)]);
        assert_vec_close(frame.movement, Vec2::new(1.0, 0.0));
        assert_vec_close(frame.aim, Vec2::new(0.0, -1.0));
        assert!(frame.aim_active);

        // Releasing one pointer keeps the other active.
        let frame = state.update(&[touch(1, 200.0, 330.0)]);
        assert!(!frame.aim_active);
        assert_vec_close(frame.movement, Vec2::new(1.0, 0.0));
        assert_eq!(state.active_pointer_ids(), vec![1]);

        // Captured stick keeps tracking outside its radius and clamps.
        let frame = state.update(&[touch(1, 500.0, 330.0)]);
        assert_vec_close(frame.movement, Vec2::new(1.0, 0.0));
        assert!(!frame.aim_active);
    }

    #[test]
    fn pointer_must_start_on_stick_to_capture_it() {
        let mut state = TouchState::new();
        // Start outside and slide into the left stick: no capture.
        let frame = state.update(&[touch(1, 400.0, 200.0)]);
        assert_eq!(frame.movement, Vec2::ZERO);
        let frame = state.update(&[touch(1, 110.0, 330.0)]);
        assert_eq!(frame.movement, Vec2::ZERO);
        // After lifting, a new press inside captures.
        let _ = state.update(&[]);
        let frame = state.update(&[touch(1, 150.0, 330.0)]);
        assert!(frame.movement.x > 0.0);
    }

    #[test]
    fn second_pointer_cannot_steal_captured_stick() {
        let mut state = TouchState::new();
        let frame = state.update(&[touch(1, 200.0, 330.0)]);
        assert_vec_close(frame.movement, Vec2::new(1.0, 0.0));
        // Second contact lands on the same stick while the first is captured.
        let frame = state.update(&[touch(1, 200.0, 330.0), touch(2, 110.0, 330.0)]);
        assert_vec_close(frame.movement, Vec2::new(1.0, 0.0));
        // First lifts; second was never captured so movement stops.
        let frame = state.update(&[touch(2, 200.0, 330.0)]);
        assert_eq!(frame.movement, Vec2::ZERO);
    }

    #[test]
    fn swipe_up_jump_latches_and_swipe_down_drops() {
        let mut state = TouchState::new();
        // Threshold defaults to 70px above stick center at y=330.
        let _ = state.update(&[touch(1, 110.0, 330.0)]);
        let frame = state.update(&[touch(1, 110.0, 270.0)]);
        assert!(!frame.swipe_up_jump, "60px is below threshold");

        let frame = state.update(&[touch(1, 110.0, 250.0)]);
        assert!(frame.swipe_up_jump, "80px crosses threshold");

        // Still held up: the jump edge does not repeat.
        let frame = state.update(&[touch(1, 110.0, 250.0)]);
        assert!(!frame.swipe_up_jump);

        // Moving back near center clears the latch, allowing another swipe.
        let frame = state.update(&[touch(1, 110.0, 320.0)]);
        assert!(!frame.swipe_up_jump);
        let frame = state.update(&[touch(1, 110.0, 240.0)]);
        assert!(frame.swipe_up_jump);

        // Swipe down past threshold drives drop-through while held.
        let frame = state.update(&[touch(1, 110.0, 410.0)]);
        assert!(frame.drop_through);
        let frame = state.update(&[touch(1, 110.0, 405.0)]);
        assert!(frame.drop_through);
        let frame = state.update(&[touch(1, 110.0, 380.0)]);
        assert!(!frame.drop_through);
    }

    #[test]
    fn aim_stick_auto_fire_threshold() {
        let mut state = TouchState::new();
        // Deadzone 16, radius 90, threshold 0.75 -> deflection 0.75 at x=680+16+0.75*74.
        let frame = state.update(&[touch(1, 735.0, 330.0)]);
        assert!(frame.aim_active);
        assert!(!frame.auto_fire);

        let frame = state.update(&[touch(1, 770.0, 330.0)]);
        assert!(frame.auto_fire);
        assert_vec_close(frame.aim, Vec2::new(1.0, 0.0));
    }

    #[test]
    fn button_press_hold_release_edges_and_multitouch() {
        let mut state = TouchState::new();
        let jump_center = state.layout().button(ButtonAction::Jump).unwrap().center;

        let frame = state.update(&[Touch {
            id: 7,
            position: jump_center,
        }]);
        assert!(frame.pressed(ButtonAction::Jump));
        assert!(frame.held(ButtonAction::Jump));
        assert!(!frame.released(ButtonAction::Jump));

        // Holding produces no new press.
        let frame = state.update(&[Touch {
            id: 7,
            position: jump_center,
        }]);
        assert!(!frame.pressed(ButtonAction::Jump));
        assert!(frame.held(ButtonAction::Jump));

        // A second pointer on the same button keeps it held after one lifts.
        let frame = state.update(&[
            Touch {
                id: 7,
                position: jump_center,
            },
            Touch {
                id: 8,
                position: jump_center,
            },
        ]);
        assert!(!frame.pressed(ButtonAction::Jump));
        assert!(frame.held(ButtonAction::Jump));

        let frame = state.update(&[Touch {
            id: 8,
            position: jump_center,
        }]);
        assert!(!frame.released(ButtonAction::Jump));
        assert!(frame.held(ButtonAction::Jump));

        let frame = state.update(&[]);
        assert!(frame.released(ButtonAction::Jump));
        assert!(!frame.held(ButtonAction::Jump));

        let frame = state.update(&[]);
        assert!(!frame.released(ButtonAction::Jump));
        assert!(!frame.held(ButtonAction::Jump));
    }

    #[test]
    fn layout_edit_drag_moves_button_without_triggering_it() {
        let mut state = TouchState::new();
        let original = state.layout().button(ButtonAction::Jump).unwrap().center;
        state.begin_layout_edit();

        let frame = state.update(&[touch(9, original.x, original.y)]);
        assert!(frame.layout_editing);
        assert!(!frame.held(ButtonAction::Jump));
        assert!(!frame.layout_changed);

        // Move by (+40, -25); the grab offset preserves the initial contact offset.
        let frame = state.update(&[touch(9, original.x + 40.0, original.y - 25.0)]);
        assert!(frame.layout_changed);
        assert!(!frame.held(ButtonAction::Jump));
        let moved = state.layout().button(ButtonAction::Jump).unwrap().center;
        assert_vec_close(moved, Vec2::new(original.x + 40.0, original.y - 25.0));

        let frame = state.update(&[]);
        assert!(!frame.layout_changed);
        state.end_layout_edit();

        // After leaving edit mode the button works at its new position.
        let frame = state.update(&[touch(10, moved.x, moved.y)]);
        assert!(frame.pressed(ButtonAction::Jump));
    }

    #[test]
    fn layout_edit_can_drag_stick_centers() {
        let mut state = TouchState::new();
        let original = state.layout().move_stick.center;
        state.begin_layout_edit();

        let frame = state.update(&[touch(1, original.x, original.y)]);
        assert!(!frame.layout_changed);
        let frame = state.update(&[touch(1, original.x + 15.0, original.y + 10.0)]);
        assert!(frame.layout_changed);
        assert_eq!(state.layout().move_stick.center, Vec2::new(125.0, 340.0));
        assert_eq!(frame.movement, Vec2::ZERO);
    }

    #[test]
    fn layout_resize_opacity_and_reset_preset() {
        let mut state = TouchState::new();
        assert!(state.resize_button(ButtonAction::Jump, 500.0));
        assert_close(
            state.layout().button(ButtonAction::Jump).unwrap().radius,
            MAX_BUTTON_RADIUS,
        );
        assert!(state.resize_button(ButtonAction::Jump, 1.0));
        assert_close(
            state.layout().button(ButtonAction::Jump).unwrap().radius,
            MIN_BUTTON_RADIUS,
        );
        assert!(!state.resize_button(ButtonAction::Jump, f32::NAN));
        assert!(state.resize_button(ButtonAction::Jump, 30.0));

        state.set_opacity(5.0);
        assert_close(state.layout().opacity, 1.0);
        state.set_opacity(-2.0);
        assert_close(state.layout().opacity, 0.0);
        state.set_opacity(f32::NAN);
        assert_close(state.layout().opacity, 0.0);

        state.layout_mut().move_stick.center = Vec2::new(1.0, 2.0);
        state.layout_mut().move_stick.radius = f32::NAN;
        state.layout_mut().sanitize();
        assert!(state.layout().move_stick.radius.is_finite());

        state.reset_layout_preset();
        let default = ControlLayout::default();
        assert_eq!(state.layout(), &default);
    }

    #[test]
    fn sanitize_clamps_custom_layout() {
        let mut layout = ControlLayout::default();
        layout.move_stick.radius = 1.0;
        layout.move_stick.deadzone = 500.0;
        layout.aim_stick.auto_fire_threshold = 4.0;
        layout.move_stick.swipe_up_threshold = -10.0;
        layout.buttons[0].radius = 1000.0;
        layout.opacity = f32::NAN;
        layout.sanitize();

        assert_close(layout.move_stick.radius, MIN_STICK_RADIUS);
        assert_close(layout.move_stick.deadzone, MIN_STICK_RADIUS);
        assert_close(layout.aim_stick.auto_fire_threshold, 1.0);
        assert_close(layout.move_stick.swipe_up_threshold, 0.0);
        assert_close(layout.buttons[0].radius, MAX_BUTTON_RADIUS);
        assert_close(layout.opacity, DEFAULT_LAYOUT_OPACITY);
    }
}
