//! Four-color wire BFS propagation, actuators, traps, timers, pumps, and teleporters.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec::Vec;
use tr_core::IVec2;

use crate::tiles::{LiquidKind, TileCell, WorldTiles};

pub const TRAP_COOLDOWN_TICKS: u64 = 30;
pub const ONE_SECOND_TICKS: u32 = 60;
pub const THREE_SECOND_TICKS: u32 = 180;
pub const FIVE_SECOND_TICKS: u32 = 300;
const MAX_LIQUID: u8 = 255;
const NEIGHBORS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// The four wire colors in canonical red, blue, green, yellow order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum WireColor {
    Red = 1,
    Blue = 2,
    Green = 3,
    Yellow = 4,
}

impl WireColor {
    pub const ALL: [Self; 4] = [Self::Red, Self::Blue, Self::Green, Self::Yellow];

    pub const fn wire_id(self) -> u8 {
        self as u8
    }

    pub const fn index(self) -> usize {
        (self as u8 - 1) as usize
    }

    pub const fn bit(self) -> u8 {
        1 << self.index()
    }

    pub fn is_on_cell(self, cell: &TileCell) -> bool {
        cell.has_wire(self.index())
    }

    pub fn set_on_cell(self, cell: &mut TileCell, present: bool) -> bool {
        cell.set_wire(self.index(), present)
    }
}

/// Mechanism kinds placed on wire circuits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MechanismKind {
    Torch,
    Door,
    DartTrap,
    SpearTrap,
    FlameTrap,
    SpikyBallTrap,
    InletPump,
    OutletPump,
    Teleporter,
    Timer { period_ticks: u32 },
    LogicLamp,
    Explosive,
}

impl MechanismKind {
    pub const fn trigger_cooldown(self) -> u64 {
        match self {
            Self::DartTrap
            | Self::SpearTrap
            | Self::FlameTrap
            | Self::SpikyBallTrap
            | Self::Explosive => TRAP_COOLDOWN_TICKS,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WireEvent {
    ActuatorToggled(IVec2, bool),
    TorchToggled(IVec2),
    DoorToggled(IVec2),
    TrapFired { pos: IVec2, kind: MechanismKind },
    Teleported { from: IVec2, to: IVec2 },
    PumpTransferred { from: IVec2, to: IVec2 },
    Explosion(IVec2),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerState {
    pub period_ticks: u32,
    pub next_fire_tick: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MechanismRegistry {
    mechanisms: BTreeMap<(i32, i32), MechanismKind>,
    active_timers: BTreeMap<(i32, i32), TimerState>,
    cooldowns: BTreeMap<(i32, i32), u64>,
}

impl MechanismRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, position: IVec2, kind: MechanismKind) -> Option<MechanismKind> {
        let key = key_of(position);
        let previous = self.mechanisms.insert(key, kind);
        if previous != Some(kind) {
            self.active_timers.remove(&key);
        }
        previous
    }

    pub fn register(&mut self, position: IVec2, kind: MechanismKind) {
        self.insert(position, kind);
    }

    pub fn kind_at(&self, position: IVec2) -> Option<MechanismKind> {
        self.mechanisms.get(&key_of(position)).copied()
    }

    pub fn active_timers(&self) -> impl Iterator<Item = (IVec2, TimerState)> + '_ {
        self.active_timers
            .iter()
            .map(|(&(x, y), &state)| (IVec2::new(x, y), state))
    }

    pub fn is_timer_active(&self, position: IVec2) -> bool {
        self.active_timers.contains_key(&key_of(position))
    }

    pub fn timer_next_fire(&self, position: IVec2) -> Option<u64> {
        self.active_timers
            .get(&key_of(position))
            .map(|state| state.next_fire_tick)
    }

    pub fn cooldown_until(&self, position: IVec2) -> u64 {
        self.cooldowns.get(&key_of(position)).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WiringEngine {
    pub registry: MechanismRegistry,
}

impl WiringEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, position: IVec2, kind: MechanismKind) {
        self.registry.register(position, kind);
    }

    pub fn trip_wire(
        &mut self,
        world: &mut WorldTiles,
        origin: IVec2,
        color: WireColor,
        current_tick: u64,
    ) -> Vec<WireEvent> {
        let mut events = Vec::new();
        self.propagate(world, origin, color, current_tick, None, &mut events);
        events
    }

    pub fn trip_all_colors(
        &mut self,
        world: &mut WorldTiles,
        origin: IVec2,
        current_tick: u64,
    ) -> Vec<WireEvent> {
        let mut events = Vec::new();
        for color in WireColor::ALL {
            self.propagate(world, origin, color, current_tick, None, &mut events);
        }
        events
    }

    pub fn tick_timers(&mut self, world: &mut WorldTiles, current_tick: u64) -> Vec<WireEvent> {
        let due: Vec<(i32, i32)> = self
            .registry
            .active_timers
            .iter()
            .filter(|(_, state)| state.next_fire_tick <= current_tick)
            .map(|(&key, _)| key)
            .collect();
        let mut events = Vec::new();
        for key in due {
            let Some(state) = self.registry.active_timers.get_mut(&key) else {
                continue;
            };
            if state.next_fire_tick > current_tick {
                continue;
            }
            advance_timer(state, current_tick);
            let origin = IVec2::new(key.0, key.1);
            for color in WireColor::ALL {
                self.propagate(world, origin, color, current_tick, Some(key), &mut events);
            }
        }
        events
    }

    fn propagate(
        &mut self,
        world: &mut WorldTiles,
        origin: IVec2,
        color: WireColor,
        current_tick: u64,
        skip_timer: Option<(i32, i32)>,
        events: &mut Vec<WireEvent>,
    ) {
        let Some(origin_cell) = world.get(origin) else {
            return;
        };
        if !color.is_on_cell(origin_cell) {
            return;
        }

        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        let mut visited = Vec::new();
        seen.insert(key_of(origin));
        queue.push_back(origin);
        while let Some(position) = queue.pop_front() {
            visited.push(position);
            for (dx, dy) in NEIGHBORS {
                let (Some(x), Some(y)) = (position.x.checked_add(dx), position.y.checked_add(dy))
                else {
                    continue;
                };
                if seen.contains(&(x, y)) {
                    continue;
                }
                let next = IVec2::new(x, y);
                let Some(cell) = world.get(next) else {
                    continue;
                };
                if !color.is_on_cell(cell) {
                    continue;
                }
                seen.insert((x, y));
                queue.push_back(next);
            }
        }

        let mut inlets = Vec::new();
        let mut outlets = Vec::new();
        let mut teleporters = Vec::new();
        for position in visited {
            let Some(cell) = world.get(position).copied() else {
                continue;
            };
            if cell.actuator {
                let new_state = !cell.actuated;
                if let Some(target) = world.get_mut(position) {
                    target.actuated = new_state;
                    events.push(WireEvent::ActuatorToggled(position, new_state));
                }
            }
            let Some(kind) = self.registry.kind_at(position) else {
                continue;
            };
            match kind {
                MechanismKind::Torch | MechanismKind::LogicLamp => {
                    events.push(WireEvent::TorchToggled(position));
                }
                MechanismKind::Door => events.push(WireEvent::DoorToggled(position)),
                MechanismKind::DartTrap
                | MechanismKind::SpearTrap
                | MechanismKind::FlameTrap
                | MechanismKind::SpikyBallTrap => {
                    if self.try_cooldown(position, current_tick, kind.trigger_cooldown()) {
                        events.push(WireEvent::TrapFired {
                            pos: position,
                            kind,
                        });
                    }
                }
                MechanismKind::Explosive => {
                    if self.try_cooldown(position, current_tick, kind.trigger_cooldown()) {
                        events.push(WireEvent::Explosion(position));
                    }
                }
                MechanismKind::InletPump => inlets.push(position),
                MechanismKind::OutletPump => outlets.push(position),
                MechanismKind::Teleporter => teleporters.push(position),
                MechanismKind::Timer { period_ticks } => {
                    if skip_timer != Some(key_of(position)) {
                        self.toggle_timer(position, period_ticks, current_tick);
                    }
                }
            }
        }

        for pair in teleporters.chunks_exact(2) {
            events.push(WireEvent::Teleported {
                from: pair[0],
                to: pair[1],
            });
        }
        for (&from, &to) in inlets.iter().zip(outlets.iter()) {
            transfer_liquid(world, from, to);
            events.push(WireEvent::PumpTransferred { from, to });
        }
    }

    fn toggle_timer(&mut self, position: IVec2, period_ticks: u32, current_tick: u64) {
        let key = key_of(position);
        if self.registry.active_timers.remove(&key).is_none() {
            let period_ticks = period_ticks.max(1);
            let next_fire_tick = current_tick.saturating_add(u64::from(period_ticks));
            self.registry.active_timers.insert(
                key,
                TimerState {
                    period_ticks,
                    next_fire_tick,
                },
            );
        }
    }

    fn try_cooldown(&mut self, position: IVec2, current_tick: u64, cooldown: u64) -> bool {
        let key = key_of(position);
        let ready_at = self.registry.cooldowns.get(&key).copied();
        if ready_at.is_some_and(|ready| current_tick < ready) {
            return false;
        }
        self.registry
            .cooldowns
            .insert(key, current_tick.saturating_add(cooldown));
        true
    }
}

fn key_of(position: IVec2) -> (i32, i32) {
    (position.x, position.y)
}

fn advance_timer(state: &mut TimerState, current_tick: u64) {
    let period = u64::from(state.period_ticks.max(1));
    let elapsed = current_tick.saturating_sub(state.next_fire_tick);
    let steps = (elapsed / period).saturating_add(1);
    let advance = steps.saturating_mul(period);
    state.next_fire_tick = state.next_fire_tick.saturating_add(advance);
}

fn transfer_liquid(world: &mut WorldTiles, from: IVec2, to: IVec2) {
    let Some(inlet) = world.get(from).copied() else {
        return;
    };
    let Some(outlet) = world.get(to).copied() else {
        return;
    };
    let kind = inlet.liquid_kind;
    if !kind.is_liquid() || inlet.liquid_amount == 0 {
        return;
    }
    if outlet.liquid_kind != LiquidKind::None && outlet.liquid_kind != kind {
        return;
    }
    let outlet_amount = if outlet.liquid_kind == kind {
        outlet.liquid_amount
    } else {
        0
    };
    let moved = inlet.liquid_amount.min(MAX_LIQUID - outlet_amount);
    if moved == 0 {
        return;
    }
    let remaining = inlet.liquid_amount - moved;
    let new_kind = if remaining == 0 {
        LiquidKind::None
    } else {
        kind
    };
    world.set_liquid(from, new_kind, remaining);
    world.set_liquid(to, kind, outlet_amount + moved);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use tr_core::TileId;

    fn wire_line(world: &mut WorldTiles, y: i32, x0: i32, x1: i32, color: WireColor) {
        for x in x0..=x1 {
            color.set_on_cell(world.get_mut(IVec2::new(x, y)).unwrap(), true);
        }
    }

    #[test]
    fn wire_color_maps_to_flags_and_ids() {
        for (index, color) in WireColor::ALL.into_iter().enumerate() {
            assert_eq!(color.index(), index);
            assert_eq!(color.wire_id(), index as u8 + 1);
            assert_eq!(color.bit(), 1 << index);
        }
    }

    #[test]
    fn bfs_stops_at_wire_gaps() {
        let mut world = WorldTiles::new(7, 3);
        wire_line(&mut world, 1, 0, 2, WireColor::Red);
        wire_line(&mut world, 1, 4, 6, WireColor::Red);
        let near = IVec2::new(2, 1);
        let far = IVec2::new(4, 1);
        let mut engine = WiringEngine::new();
        engine.register(near, MechanismKind::Torch);
        engine.register(far, MechanismKind::Torch);
        let events = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Red, 0);
        assert_eq!(events, vec![WireEvent::TorchToggled(near)]);
    }

    #[test]
    fn wire_colors_stay_isolated_when_crossing() {
        let mut world = WorldTiles::new(5, 5);
        wire_line(&mut world, 2, 0, 4, WireColor::Red);
        for y in 0..=4 {
            let cell = world.get_mut(IVec2::new(2, y)).unwrap();
            WireColor::Blue.set_on_cell(cell, true);
        }
        let red_end = IVec2::new(4, 2);
        let blue_end = IVec2::new(2, 4);
        let mut engine = WiringEngine::new();
        engine.register(red_end, MechanismKind::Torch);
        engine.register(blue_end, MechanismKind::Door);
        let red = engine.trip_wire(&mut world, IVec2::new(0, 2), WireColor::Red, 0);
        assert_eq!(red, vec![WireEvent::TorchToggled(red_end)]);
        let blue = engine.trip_wire(&mut world, IVec2::new(2, 0), WireColor::Blue, 0);
        assert_eq!(blue, vec![WireEvent::DoorToggled(blue_end)]);
    }

    #[test]
    fn actuator_toggles_solid_tiles() {
        let mut world = WorldTiles::new(3, 2);
        wire_line(&mut world, 1, 0, 2, WireColor::Green);
        let pos = IVec2::new(1, 1);
        let tile = TileId::new(7).unwrap();
        world.set_tile(pos, tile);
        world.get_mut(pos).unwrap().actuator = true;
        let mut engine = WiringEngine::new();
        let on = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Green, 0);
        assert_eq!(on, vec![WireEvent::ActuatorToggled(pos, true)]);
        assert!(world.get(pos).unwrap().actuated);
        assert_eq!(world.get(pos).unwrap().active, Some(tile));
        let off = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Green, 1);
        assert_eq!(off, vec![WireEvent::ActuatorToggled(pos, false)]);
        assert!(!world.get(pos).unwrap().actuated);
    }

    #[test]
    fn trap_cooldown_prevents_rapid_spam() {
        let mut world = WorldTiles::new(4, 2);
        wire_line(&mut world, 1, 0, 3, WireColor::Red);
        let trap = IVec2::new(2, 1);
        let origin = IVec2::new(0, 1);
        let mut engine = WiringEngine::new();
        engine.register(trap, MechanismKind::DartTrap);
        let fired = vec![WireEvent::TrapFired {
            pos: trap,
            kind: MechanismKind::DartTrap,
        }];
        assert_eq!(
            engine.trip_wire(&mut world, origin, WireColor::Red, 100),
            fired
        );
        assert!(
            engine
                .trip_wire(&mut world, origin, WireColor::Red, 129)
                .is_empty()
        );
        assert_eq!(
            engine.trip_wire(&mut world, origin, WireColor::Red, 130),
            fired
        );
    }

    #[test]
    fn pump_moves_water_from_inlet_to_outlet() {
        let mut world = WorldTiles::new(5, 2);
        wire_line(&mut world, 1, 0, 4, WireColor::Blue);
        let inlet = IVec2::new(1, 1);
        let outlet = IVec2::new(3, 1);
        world.set_liquid(inlet, LiquidKind::Water, 120);
        let mut engine = WiringEngine::new();
        engine.register(inlet, MechanismKind::InletPump);
        engine.register(outlet, MechanismKind::OutletPump);
        let events = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Blue, 0);
        assert_eq!(
            events,
            vec![WireEvent::PumpTransferred {
                from: inlet,
                to: outlet
            }]
        );
        assert_eq!(world.get(inlet).unwrap().liquid_kind, LiquidKind::None);
        assert_eq!(world.get(outlet).unwrap().liquid_amount, 120);
    }

    #[test]
    fn teleporter_pairs_two_pads_on_same_color() {
        let mut world = WorldTiles::new(5, 2);
        wire_line(&mut world, 1, 0, 4, WireColor::Yellow);
        let a = IVec2::new(1, 1);
        let b = IVec2::new(3, 1);
        let mut engine = WiringEngine::new();
        engine.register(a, MechanismKind::Teleporter);
        engine.register(b, MechanismKind::Teleporter);
        let events = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Yellow, 0);
        assert_eq!(events, vec![WireEvent::Teleported { from: a, to: b }]);
    }

    #[test]
    fn one_second_timer_fires_every_sixty_ticks() {
        let mut world = WorldTiles::new(5, 2);
        wire_line(&mut world, 1, 0, 4, WireColor::Red);
        let timer = IVec2::new(1, 1);
        let lamp = IVec2::new(4, 1);
        let mut engine = WiringEngine::new();
        engine.register(
            timer,
            MechanismKind::Timer {
                period_ticks: ONE_SECOND_TICKS,
            },
        );
        engine.register(lamp, MechanismKind::Torch);
        let start = engine.trip_wire(&mut world, IVec2::new(0, 1), WireColor::Red, 0);
        assert!(start.contains(&WireEvent::TorchToggled(lamp)));
        assert!(engine.registry.is_timer_active(timer));
        assert!(engine.tick_timers(&mut world, 59).is_empty());
        assert_eq!(
            engine.tick_timers(&mut world, 60),
            vec![WireEvent::TorchToggled(lamp)]
        );
        assert_eq!(
            engine.tick_timers(&mut world, 120),
            vec![WireEvent::TorchToggled(lamp)]
        );
        assert_eq!(engine.registry.timer_next_fire(timer), Some(180));
    }
}
