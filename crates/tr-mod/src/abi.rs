//! Native mod ABI v1. All imports accept either `tr_mod` or `env` as module.
//! Strings are UTF-8 byte ranges, without trailing NUL. Coordinates and
//! velocities are f32, all remaining parameters are i32. Getters return
//! values immediately. Other calls return nothing and queue commands.
//!
//! | Import | Parameters | Result |
//! | --- | --- | --- |
//! | tr_log | ptr, len | |
//! | tr_chat | ptr, len, r, g, b | |
//! | tr_spawn_item | item_id, stack, x, y | |
//! | tr_give_item | item_id, stack | |
//! | tr_add_buff | buff_id, ticks | |
//! | tr_spawn_npc | npc_id, x, y | |
//! | tr_spawn_projectile | proj_id, x, y, vx, vy, damage | |
//! | tr_get_tile | tx, ty (both i32) | i32, -1 if empty or outside the world |
//! | tr_set_tile | tx, ty, tile_id (all i32) | -1 as tile_id clears the tile |
//! | tr_get_player_x, tr_get_player_y | | f32 |
//! | tr_get_player_life | | i32 |
//! | tr_heal_player | amount | |
//! | tr_world_tick | | i64 |
//! | tr_world_time | | f32 |
//! | tr_is_day | | i32, 0 or 1 |
//! | tr_play_sound | sound_id | |
//!
//! The game applies commands after the hook succeeds. The consumer still
//! validates world bounds, catalog IDs and gameplay permissions.
#![forbid(unsafe_code)]

use crate::wasm_vm::{HostResolver, Val, ValType, WasmError};
use tr_core::Color;

pub const MOD_ABI_VERSION: u32 = 1;

#[derive(Clone, Copy, Default)]
pub struct ModWorldView<'a> {
    pub tick: u64,
    pub world_time: f32,
    pub is_day: bool,
    pub player_x: f32,
    pub player_y: f32,
    pub player_life: i32,
    pub player_max_life: i32,
    /// Return the active tile ID, or -1 for an empty or out-of-bounds tile.
    pub tile_reader: Option<&'a dyn Fn(i32, i32) -> i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModHostCommand {
    Log {
        mod_id: String,
        message: String,
    },
    ChatMessage {
        mod_id: String,
        text: String,
        color: Color,
    },
    SpawnItem {
        item_id: u16,
        stack: u16,
        world_x: f32,
        world_y: f32,
    },
    GivePlayerItem {
        item_id: u16,
        stack: u16,
    },
    AddBuff {
        buff_id: u16,
        ticks: u32,
    },
    SpawnNpc {
        npc_id: u16,
        world_x: f32,
        world_y: f32,
    },
    SpawnProjectile {
        proj_id: u16,
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        damage: i32,
    },
    /// A tile ID of -1 breaks the tile.
    SetTile {
        tx: i32,
        ty: i32,
        tile_id: i32,
    },
    HealPlayer {
        amount: i32,
    },
    PlaySound {
        sound_id: u16,
    },
}

/// One transaction per hook, including any guest allocation calls.
pub(crate) struct ModHost<'a> {
    id: &'a str,
    view: &'a ModWorldView<'a>,
    pub(crate) commands: Vec<ModHostCommand>,
    text_left: usize,
}

impl<'a> ModHost<'a> {
    pub(crate) fn new(id: &'a str, view: &'a ModWorldView<'a>) -> Self {
        Self {
            id,
            view,
            commands: Vec::new(),
            text_left: 65_536,
        }
    }
    fn text(&mut self, memory: &[u8], ptr: i32, len: i32) -> Result<String, WasmError> {
        let bytes = memory
            .get(ptr as u32 as usize..)
            .and_then(|tail| tail.get(..len as u32 as usize))
            .ok_or(WasmError::OutOfBoundsMemory)?;
        self.text_left = self
            .text_left
            .checked_sub(bytes.len())
            .and_then(|left| left.checked_sub(self.id.len()))
            .ok_or_else(|| WasmError::Trap("host text limit".into()))?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| WasmError::Trap("invalid UTF-8".into()))
    }
}

fn narrow<T: TryFrom<i32>>(n: i32) -> Result<T, WasmError> {
    T::try_from(n).map_err(|_| WasmError::Trap("host integer out of range".into()))
}

impl HostResolver for ModHost<'_> {
    fn validate_import(
        &self,
        module: &str,
        name: &str,
        params: &[ValType],
        results: &[ValType],
    ) -> Result<(), WasmError> {
        use ValType::*;
        let unknown = || WasmError::UnknownImport(module.into(), name.into());
        if !matches!(module, "tr_mod" | "env") {
            return Err(unknown());
        }
        let (args, ret): (&[ValType], &[ValType]) = match name {
            "tr_log" | "tr_give_item" | "tr_add_buff" => (&[I32, I32], &[]),
            "tr_chat" => (&[I32, I32, I32, I32, I32], &[]),
            "tr_spawn_item" => (&[I32, I32, F32, F32], &[]),
            "tr_spawn_npc" => (&[I32, F32, F32], &[]),
            "tr_spawn_projectile" => (&[I32, F32, F32, F32, F32, I32], &[]),
            "tr_get_tile" => (&[I32, I32], &[I32]),
            "tr_set_tile" => (&[I32, I32, I32], &[]),
            "tr_get_player_x" | "tr_get_player_y" | "tr_world_time" => (&[], &[F32]),
            "tr_get_player_life" | "tr_is_day" => (&[], &[I32]),
            "tr_heal_player" | "tr_play_sound" => (&[I32], &[]),
            "tr_world_tick" => (&[], &[I64]),
            _ => return Err(unknown()),
        };
        if (params, results) != (args, ret) {
            return Err(WasmError::TypeMismatch);
        }
        Ok(())
    }

    fn call(
        &mut self,
        module: &str,
        name: &str,
        args: &[Val],
        memory: &mut [u8],
    ) -> Result<Vec<Val>, WasmError> {
        use ModHostCommand::*;
        use Val::*;
        if !matches!(module, "tr_mod" | "env") {
            return Err(WasmError::UnknownImport(module.into(), name.into()));
        }
        if args.iter().any(|v| matches!(v,F32(f) if !f.is_finite())) {
            return Err(WasmError::Trap("nonfinite host coordinate".into()));
        }
        let command = match (name, args) {
            ("tr_log", &[I32(ptr), I32(len)]) => Log {
                message: self.text(memory, ptr, len)?,
                mod_id: self.id.into(),
            },
            ("tr_chat", &[I32(ptr), I32(len), I32(r), I32(g), I32(b)]) => ChatMessage {
                text: self.text(memory, ptr, len)?,
                mod_id: self.id.into(),
                color: Color::rgb(narrow(r)?, narrow(g)?, narrow(b)?),
            },
            ("tr_spawn_item", &[I32(id), I32(stack), F32(world_x), F32(world_y)]) => SpawnItem {
                item_id: narrow(id)?,
                stack: narrow(stack)?,
                world_x,
                world_y,
            },
            ("tr_give_item", &[I32(id), I32(stack)]) => GivePlayerItem {
                item_id: narrow(id)?,
                stack: narrow(stack)?,
            },
            ("tr_add_buff", &[I32(id), I32(ticks)]) => AddBuff {
                buff_id: narrow(id)?,
                ticks: narrow(ticks)?,
            },
            ("tr_spawn_npc", &[I32(id), F32(world_x), F32(world_y)]) => SpawnNpc {
                npc_id: narrow(id)?,
                world_x,
                world_y,
            },
            ("tr_spawn_projectile", &[I32(id), F32(x), F32(y), F32(vx), F32(vy), I32(damage)]) => {
                SpawnProjectile {
                    proj_id: narrow(id)?,
                    x,
                    y,
                    vx,
                    vy,
                    damage,
                }
            }
            ("tr_get_tile", &[I32(tx), I32(ty)]) => {
                return Ok(vec![I32(self
                    .view
                    .tile_reader
                    .map_or(-1, |read| read(tx, ty)))]);
            }
            ("tr_set_tile", &[I32(tx), I32(ty), I32(tile_id)]) if tile_id >= -1 => {
                SetTile { tx, ty, tile_id }
            }
            ("tr_get_player_x", []) => return Ok(vec![F32(self.view.player_x)]),
            ("tr_get_player_y", []) => return Ok(vec![F32(self.view.player_y)]),
            ("tr_get_player_life", []) => return Ok(vec![I32(self.view.player_life)]),
            ("tr_heal_player", &[I32(amount)]) => HealPlayer { amount },
            ("tr_world_tick", []) => return Ok(vec![I64(self.view.tick as i64)]),
            ("tr_world_time", []) => return Ok(vec![F32(self.view.world_time)]),
            ("tr_is_day", []) => return Ok(vec![I32(i32::from(self.view.is_day))]),
            ("tr_play_sound", &[I32(id)]) => PlaySound {
                sound_id: narrow(id)?,
            },
            _ => return Err(WasmError::TypeMismatch),
        };
        if self.commands.len() >= 1024 {
            return Err(WasmError::Trap("host command limit".into()));
        }
        self.commands.push(command);
        Ok(Vec::new())
    }
}
