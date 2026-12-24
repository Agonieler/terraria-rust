//! Sandboxed mod dispatch. Hooks run in load order with a fresh budget.
//! A trap discards that invocation's commands and disables the faulty mod.
#![forbid(unsafe_code)]

use crate::abi::{ModHost, ModHostCommand, ModWorldView};
use crate::wasm_vm::{DEFAULT_FUEL, Instance, Module, Val, WasmError};
use Val::{F32, I32};

#[derive(Debug)]
pub struct LoadedWasmMod {
    pub mod_id: String,
    pub enabled: bool,
    instance: Instance,
}

#[derive(Debug)]
pub struct ModRuntime {
    mods: Vec<LoadedWasmMod>,
    fuel_per_hook: u64,
    errors: Vec<String>,
}

impl Default for ModRuntime {
    fn default() -> Self {
        Self {
            mods: Vec::new(),
            fuel_per_hook: DEFAULT_FUEL,
            errors: Vec::new(),
        }
    }
}

impl ModRuntime {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_fuel_per_hook(&mut self, fuel: u64) {
        self.fuel_per_hook = fuel;
    }
    pub fn errors(&self) -> &[String] {
        &self.errors
    }
    pub fn mods(&self) -> &[LoadedWasmMod] {
        &self.mods
    }
    pub fn clear(&mut self) {
        self.mods.clear();
        self.errors.clear();
    }
    pub fn active_count(&self) -> usize {
        self.mods.iter().filter(|m| m.enabled).count()
    }

    /// Start and optional `on_load()` commands are returned together. A failed
    /// initialization never publishes a partially loaded mod.
    pub fn load_wasm_mod(
        &mut self,
        mod_id: impl Into<String>,
        wasm_bytes: &[u8],
        view: &ModWorldView<'_>,
    ) -> Result<Vec<ModHostCommand>, WasmError> {
        let mod_id = mod_id.into();
        let mut host = ModHost::new(&mod_id, view);
        let loaded = (|| {
            let module = Module::decode(wasm_bytes)?;
            let mut instance = Instance::with_fuel(module, &mut host, self.fuel_per_hook)?;
            if instance.has_export("on_load") {
                instance.set_fuel(self.fuel_per_hook);
                instance.call("on_load", &[], &mut host)?;
            }
            Ok(instance)
        })();
        match loaded {
            Ok(instance) => {
                let commands = host.commands;
                self.mods.push(LoadedWasmMod {
                    mod_id,
                    enabled: true,
                    instance,
                });
                Ok(commands)
            }
            Err(e) => {
                record_error(&mut self.errors, &mod_id, "load/on_load", &e);
                Err(e)
            }
        }
    }

    fn dispatch(
        &mut self,
        name: &str,
        view: &ModWorldView<'_>,
        args: &[Val],
        chat: Option<(&str, &str)>,
    ) -> Vec<ModHostCommand> {
        let mut commands = Vec::new();
        for loaded in &mut self.mods {
            let guest = &mut loaded.instance;
            if !loaded.enabled || !guest.has_export(name) {
                continue;
            }
            guest.set_fuel(self.fuel_per_hook);
            let mut host = ModHost::new(&loaded.mod_id, view);
            let result = if let Some((cmd, params)) = chat {
                chat_arguments(guest, &mut host, cmd, params)
                    .and_then(|argv| guest.call(name, &argv, &mut host))
            } else {
                guest.call(name, args, &mut host)
            };
            match result {
                Ok(_) => commands.extend(host.commands),
                Err(e) => {
                    loaded.enabled = false;
                    record_error(&mut self.errors, &loaded.mod_id, name, &e);
                }
            }
        }
        commands
    }
    pub fn on_world_load(&mut self, view: &ModWorldView<'_>) -> Vec<ModHostCommand> {
        self.dispatch("on_world_load", view, &[], None)
    }
    pub fn on_tick(&mut self, view: &ModWorldView<'_>) -> Vec<ModHostCommand> {
        self.dispatch("on_tick", view, &[], None)
    }
    pub fn on_player_use_item(
        &mut self,
        item_id: u16,
        x: f32,
        y: f32,
        view: &ModWorldView<'_>,
    ) -> Vec<ModHostCommand> {
        self.dispatch(
            "on_player_use_item",
            view,
            &[I32(item_id.into()), F32(x), F32(y)],
            None,
        )
    }
    pub fn on_npc_killed(
        &mut self,
        npc_id: u16,
        x: f32,
        y: f32,
        view: &ModWorldView<'_>,
    ) -> Vec<ModHostCommand> {
        self.dispatch(
            "on_npc_killed",
            view,
            &[I32(npc_id.into()), F32(x), F32(y)],
            None,
        )
    }
    pub fn on_tile_mined(
        &mut self,
        tile_id: u16,
        tx: i32,
        ty: i32,
        view: &ModWorldView<'_>,
    ) -> Vec<ModHostCommand> {
        self.dispatch(
            "on_tile_mined",
            view,
            &[I32(tile_id.into()), I32(tx), I32(ty)],
            None,
        )
    }
    /// Guests reserve the last 4 KiB of page zero or export
    /// `tr_alloc(size: i32) -> i32` for one contiguous command buffer.
    /// Allocator and hook share fuel. The guest owns the buffer's lifetime.
    pub fn on_chat_command(
        &mut self,
        cmd: &str,
        args: &str,
        view: &ModWorldView<'_>,
    ) -> Vec<ModHostCommand> {
        self.dispatch("on_chat_command", view, &[], Some((cmd, args)))
    }
}

fn record_error(errors: &mut Vec<String>, id: &str, hook: &str, err: &WasmError) {
    if errors.len() >= 128 {
        errors.remove(0);
    }
    errors.push(format!("{id} {hook}: {err}"));
}

fn chat_arguments(
    guest: &mut Instance,
    host: &mut ModHost<'_>,
    cmd: &str,
    args: &str,
) -> Result<[Val; 4], WasmError> {
    use WasmError::OutOfBoundsMemory;
    let size = cmd
        .len()
        .checked_add(args.len())
        .and_then(|n| n.checked_add(2))
        .ok_or(OutOfBoundsMemory)?;
    let start = if guest.has_export("tr_alloc") {
        let size = i32::try_from(size).map_err(|_| OutOfBoundsMemory)?;
        match guest.call("tr_alloc", &[I32(size)], host)?.as_slice() {
            &[I32(ptr)] => ptr as u32 as usize,
            _ => return Err(WasmError::TypeMismatch),
        }
    } else {
        if size > 4096 {
            return Err(OutOfBoundsMemory);
        }
        0xf000
    };
    let buf = guest
        .memory_mut()
        .get_mut(start..)
        .and_then(|tail| tail.get_mut(..size))
        .ok_or(OutOfBoundsMemory)?;
    let (first, second) = buf.split_at_mut(cmd.len() + 1);
    first[..cmd.len()].copy_from_slice(cmd.as_bytes());
    first[cmd.len()] = 0;
    second[..args.len()].copy_from_slice(args.as_bytes());
    second[args.len()] = 0;
    Ok([
        I32(start as i32),
        I32(cmd.len() as i32),
        I32((start + first.len()) as i32),
        I32(args.len() as i32),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wasm_vm::{CodeBuilder, ValType, WasmBuilder};
    use ModHostCommand::*;
    use ValType::{F32, I32, I64};
    use tr_core::Color;

    fn import(b: &mut WasmBuilder, name: &str, args: &[ValType], ret: &[ValType]) -> u32 {
        let ty = b.add_type(args, ret);
        b.add_import_func("tr_mod", name, ty)
    }
    fn hook(b: &mut WasmBuilder, name: &str, args: &[ValType], code: &CodeBuilder) -> u32 {
        let ty = b.add_type(args, []);
        b.add_func(ty, [], code, name)
    }
    fn load(b: &WasmBuilder) -> ModRuntime {
        let mut runtime = ModRuntime::new();
        runtime
            .load_wasm_mod("test", &b.finish(), &ModWorldView::default())
            .unwrap();
        runtime
    }

    #[test]
    fn start_load_chat_and_world_load_with_data() {
        let mut b = WasmBuilder::new();
        let log = import(&mut b, "tr_log", &[I32, I32], &[]);
        let chat = import(&mut b, "tr_chat", &[I32; 5], &[]);
        let ty = b.add_type([I32], []);
        let sound = b.add_import_func("env", "tr_play_sound", ty);
        b.add_memory(1, None);
        b.add_data_segment(8, "hi 🦀");
        let start = hook(
            &mut b,
            "init",
            &[],
            CodeBuilder::new().i32_const(8).i32_const(2).call(log),
        );
        b.set_start(start);
        hook(
            &mut b,
            "on_load",
            &[],
            CodeBuilder::new()
                .i32_const(8)
                .i32_const(7)
                .i32_const(255)
                .i32_const(128)
                .i32_const(3)
                .call(chat),
        );
        hook(
            &mut b,
            "on_world_load",
            &[],
            CodeBuilder::new().i32_const(18).call(sound),
        );
        let mut runtime = ModRuntime::new();
        let view = ModWorldView::default();
        assert_eq!(
            runtime.load_wasm_mod("hello", &b.finish(), &view),
            Ok(vec![
                Log {
                    mod_id: "hello".into(),
                    message: "hi".into()
                },
                ChatMessage {
                    mod_id: "hello".into(),
                    text: "hi 🦀".into(),
                    color: Color::rgb(255, 128, 3)
                }
            ])
        );
        assert_eq!(
            runtime.on_world_load(&view),
            vec![PlaySound { sound_id: 18 }]
        );
        assert!(runtime.on_tick(&view).is_empty());
        assert_eq!(runtime.active_count(), 1);
        runtime.clear();
        assert_eq!(runtime.active_count(), 0);
    }

    #[test]
    fn tick_uses_snapshot_and_refreshes_fuel() {
        let mut b = WasmBuilder::new();
        let x = import(&mut b, "tr_get_player_x", &[], &[F32]);
        let y = import(&mut b, "tr_get_player_y", &[], &[F32]);
        let life = import(&mut b, "tr_get_player_life", &[], &[I32]);
        let tick = import(&mut b, "tr_world_tick", &[], &[I64]);
        let day = import(&mut b, "tr_is_day", &[], &[I32]);
        let time = import(&mut b, "tr_world_time", &[], &[F32]);
        let heal = import(&mut b, "tr_heal_player", &[I32], &[]);
        let spawn = import(&mut b, "tr_spawn_item", &[I32, I32, F32, F32], &[]);
        let buff = import(&mut b, "tr_add_buff", &[I32, I32], &[]);
        hook(
            &mut b,
            "on_tick",
            &[],
            CodeBuilder::new()
                .call(day)
                .if_void()
                .call(tick)
                .i32_wrap_i64()
                .i32_const(2)
                .call(x)
                .call(y)
                .call(spawn)
                .i32_const(100)
                .call(life)
                .i32_sub()
                .call(heal)
                .else_()
                .i32_const(32)
                .call(time)
                .op(0xa8)
                .call(buff)
                .end(),
        );
        let mut runtime = load(&b);
        runtime.set_fuel_per_hook(15);
        let mut view = ModWorldView {
            player_x: 100.25,
            player_y: 45.,
            player_life: 39,
            is_day: true,
            tick: (1 << 32) + 23,
            world_time: 42.5,
            ..ModWorldView::default()
        };
        assert_eq!(
            runtime.on_tick(&view),
            vec![
                SpawnItem {
                    item_id: 23,
                    stack: 2,
                    world_x: 100.25,
                    world_y: 45.
                },
                HealPlayer { amount: 61 }
            ]
        );
        view.is_day = false;
        assert_eq!(
            runtime.on_tick(&view),
            vec![AddBuff {
                buff_id: 32,
                ticks: 42
            }]
        );
        assert!(runtime.errors().is_empty());
    }

    #[test]
    fn tile_mined_reads_and_clears_matching_neighbor() {
        let mut b = WasmBuilder::new();
        let read = import(&mut b, "tr_get_tile", &[I32, I32], &[I32]);
        let write = import(&mut b, "tr_set_tile", &[I32; 3], &[]);
        hook(
            &mut b,
            "on_tile_mined",
            &[I32; 3],
            CodeBuilder::new()
                .local_get(1)
                .i32_const(1)
                .i32_add()
                .local_get(2)
                .call(read)
                .local_get(0)
                .i32_eq()
                .if_void()
                .local_get(1)
                .i32_const(1)
                .i32_add()
                .local_get(2)
                .i32_const(-1)
                .call(write)
                .end(),
        );
        let mut runtime = load(&b);
        let view = ModWorldView {
            tile_reader: Some(&|x, y| if (x, y) == (11, 20) { 45 } else { -1 }),
            ..ModWorldView::default()
        };
        assert_eq!(
            runtime.on_tile_mined(45, 10, 20, &view),
            vec![SetTile {
                tx: 11,
                ty: 20,
                tile_id: -1
            }]
        );
        assert!(
            runtime
                .on_tile_mined(45, 10, 20, &ModWorldView::default())
                .is_empty()
        );
        assert!(runtime.on_tile_mined(43, 10, 20, &view).is_empty());
    }

    #[test]
    fn boss_kill_reward_and_item_use_projectile() {
        let mut b = WasmBuilder::new();
        let give = import(&mut b, "tr_give_item", &[I32, I32], &[]);
        let spawn = import(&mut b, "tr_spawn_npc", &[I32, F32, F32], &[]);
        let shot = import(
            &mut b,
            "tr_spawn_projectile",
            &[I32, F32, F32, F32, F32, I32],
            &[],
        );
        hook(
            &mut b,
            "on_npc_killed",
            &[I32, F32, F32],
            CodeBuilder::new()
                .local_get(0)
                .i32_const(4)
                .i32_eq()
                .if_void()
                .i32_const(5000)
                .i32_const(3)
                .call(give)
                .i32_const(7)
                .local_get(1)
                .local_get(2)
                .call(spawn)
                .end(),
        );
        hook(
            &mut b,
            "on_player_use_item",
            &[I32, F32, F32],
            CodeBuilder::new()
                .local_get(0)
                .local_get(1)
                .local_get(2)
                .f32_const(0.)
                .f32_const(-5.5)
                .i32_const(100)
                .call(shot),
        );
        let mut runtime = load(&b);
        let view = ModWorldView::default();
        assert!(runtime.on_npc_killed(3, 1., 2., &view).is_empty());
        assert_eq!(
            runtime.on_npc_killed(4, 1., 2., &view),
            vec![
                GivePlayerItem {
                    item_id: 5000,
                    stack: 3
                },
                SpawnNpc {
                    npc_id: 7,
                    world_x: 1.,
                    world_y: 2.
                }
            ]
        );
        assert_eq!(
            runtime.on_player_use_item(50, 3., 4., &view),
            vec![SpawnProjectile {
                proj_id: 50,
                x: 3.,
                y: 4.,
                vx: 0.,
                vy: -5.5,
                damage: 100
            }]
        );
    }

    fn echo(alloc: Option<i32>) -> WasmBuilder {
        let mut b = WasmBuilder::new();
        let log = import(&mut b, "tr_log", &[I32, I32], &[]);
        b.add_memory(1, None);
        if let Some(addr) = alloc {
            let ty = b.add_type([I32], [I32]);
            b.add_func(ty, [], CodeBuilder::new().i32_const(addr), "tr_alloc");
        }
        hook(
            &mut b,
            "on_chat_command",
            &[I32; 4],
            CodeBuilder::new()
                .local_get(0)
                .local_get(1)
                .call(log)
                .local_get(2)
                .local_get(3)
                .call(log),
        );
        b
    }

    #[test]
    fn chat_command_utf8_scratch_and_allocator() {
        for addr in [None, Some(100)] {
            let mut runtime = load(&echo(addr));
            let view = ModWorldView::default();
            assert_eq!(
                runtime.on_chat_command("é", "hi 🌙", &view),
                vec![
                    Log {
                        mod_id: "test".into(),
                        message: "é".into()
                    },
                    Log {
                        mod_id: "test".into(),
                        message: "hi 🌙".into()
                    },
                ]
            );
            let ptr = addr.unwrap_or(0xf000) as usize;
            assert_eq!(
                &runtime.mods()[0].instance.memory()[ptr..ptr + 11],
                "é\0hi 🌙\0".as_bytes()
            );
            assert_eq!(runtime.on_chat_command("", "", &view).len(), 2);
        }
    }

    #[test]
    fn allocator_bounds_and_fuel_are_shared_with_chat_hook() {
        let view = ModWorldView::default();
        for (ptr, fuel, expected) in [
            (-1, 100, "OutOfBoundsMemory"),
            (65534, 100, "OutOfBoundsMemory"),
            (32, 8, "FuelExhausted"),
        ] {
            let mut runtime = load(&echo(Some(ptr)));
            runtime.set_fuel_per_hook(fuel);
            assert!(runtime.on_chat_command("a", "b", &view).is_empty());
            assert!(runtime.errors()[0].contains(expected));
            assert_eq!(runtime.active_count(), 0);
        }
    }

    #[test]
    fn failed_mod_discards_commands_and_other_mod_keeps_running() {
        let view = ModWorldView::default();
        let mut runtime = ModRuntime::new();
        runtime.set_fuel_per_hook(25);
        for (name, tail) in [
            ("loop", &[3, 0x40, 12, 0, 11][..]),
            ("trap", &[0]),
            ("ok", &[]),
        ] {
            let mut b = WasmBuilder::new();
            let sound = import(&mut b, "tr_play_sound", &[I32], &[]);
            hook(
                &mut b,
                "on_tick",
                &[],
                CodeBuilder::new().i32_const(5).call(sound).raw(tail),
            );
            runtime.load_wasm_mod(name, &b.finish(), &view).unwrap();
        }
        for _ in 0..2 {
            assert_eq!(runtime.on_tick(&view), vec![PlaySound { sound_id: 5 }]);
        }
        assert_eq!(runtime.active_count(), 1);
        assert_eq!(runtime.errors().len(), 2);
        assert!(runtime.errors()[0].contains("loop on_tick: FuelExhausted"));
        assert!(runtime.errors()[1].contains("trap on_tick: Trap"));
        runtime.clear();
        assert!(runtime.errors().is_empty());
    }

    #[test]
    fn rejected_imports_bad_strings_and_start_traps_do_not_load() {
        let view = ModWorldView::default();
        let mut rt = ModRuntime::new();
        let mut b = WasmBuilder::new();
        import(&mut b, "unknown", &[], &[]);
        assert!(matches!(
            rt.load_wasm_mod("bad", &b.finish(), &view),
            Err(WasmError::UnknownImport(..))
        ));
        let mut b = WasmBuilder::new();
        import(&mut b, "tr_world_tick", &[], &[I32]);
        assert_eq!(
            rt.load_wasm_mod("bad", &b.finish(), &view),
            Err(WasmError::TypeMismatch)
        );
        let mut b = WasmBuilder::new();
        let log = import(&mut b, "tr_log", &[I32, I32], &[]);
        b.add_memory(1, None);
        b.add_data_segment(0, [255]);
        hook(
            &mut b,
            "on_load",
            &[],
            CodeBuilder::new().i32_const(0).i32_const(1).call(log),
        );
        assert!(matches!(
            rt.load_wasm_mod("bad", &b.finish(), &view),
            Err(WasmError::Trap(_))
        ));
        let init = hook(&mut b, "init", &[], CodeBuilder::new().loop_().br(0).end());
        b.set_start(init);
        rt.set_fuel_per_hook(10);
        assert_eq!(
            rt.load_wasm_mod("bad", &b.finish(), &view),
            Err(WasmError::FuelExhausted)
        );
        assert_eq!(rt.active_count(), 0);
        assert_eq!(rt.errors().len(), 4);
    }
}
