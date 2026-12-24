//! Bridge between native mod packages, Workshop preferences and live sessions.
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tr_core::{BuffId, Color, IVec2, ItemId, NpcId, ProjId, TileId, Vec2};
use tr_mod::abi::{ModHostCommand, ModWorldView};
use tr_mod::builtin_mods::{builtin_mod_packages, install_builtin_trmods_if_empty};
use tr_mod::loader::ModManager;
use tr_mod::manifest::{MOD_ITEM_ID_START, MOD_NPC_ID_START, ModItemDef, ModNpcDef, ModRecipeDef};
use tr_mod::runtime::ModRuntime;
use tr_sim::catalog::{GameCatalog, ItemDef, NpcDef, UseStyle};
use tr_sim::inventory::ItemStack;
use tr_sim::npc::{Npc, NpcAiStyle, vanilla_template};
use tr_sim::projectile::{ProjAiStyle, Projectile};
use tr_sim::recipes::{Ingredient, Recipe};
use tr_sim::session::GameSession;
use tr_ui::menus::{WorkshopPack, WorkshopState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModHostReport {
    pub mods_discovered: usize,
    pub mods_enabled: usize,
    pub wasm_active: usize,
    pub items_injected: usize,
    pub recipes_injected: usize,
    pub npcs_injected: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ActiveModHost {
    pub manager: ModManager,
    pub runtime: ModRuntime,
    pub last_chat_log: Vec<(String, Color)>,
    pub log: Vec<(String, String)>,
    pub sound_requests: Vec<u16>,
    pending_load: Vec<ModHostCommand>,
    discovery_errors: Vec<String>,
    save_error: Option<String>,
    bindings: RefCell<SessionBindings>,
    injected: Cell<(usize, usize, usize)>,
}

impl ActiveModHost {
    pub fn load_from_dir(mods_dir: &Path) -> Self {
        // Read-only profiles can still run the in-memory copies.
        let _ = install_builtin_trmods_if_empty(mods_dir);
        // Use the diagnostic form of discover so corrupt archives remain visible.
        let (manager, errors) = ModManager::discover_with_errors(mods_dir, builtin_mod_packages());
        let mut host = Self {
            manager,
            discovery_errors: errors
                .into_iter()
                .map(|(path, err)| format!("{}: {err}", path.display()))
                .collect(),
            ..Self::default()
        };
        host.rebuild_runtime();
        host
    }

    fn rebuild_runtime(&mut self) {
        self.runtime.clear();
        self.pending_load.clear();
        self.injected.set((0, 0, 0));
        self.bindings.get_mut().errors.clear();
        for package in self.manager.enabled_packages() {
            if let Some(bytes) = &package.wasm_bytes {
                // The runtime retains load errors. Successful initializers may
                // queue gameplay commands before a session is available.
                if let Ok(commands) = self.runtime.load_wasm_mod(
                    &package.manifest.id,
                    bytes,
                    &ModWorldView::default(),
                ) {
                    self.pending_load.extend(commands);
                }
            }
        }
    }

    pub fn reload(&mut self) -> ModHostReport {
        *self = Self::load_from_dir(&self.manager.mods_dir);
        self.report()
    }

    pub fn report(&self) -> ModHostReport {
        let (items_injected, recipes_injected, npcs_injected) = self.injected.get();
        let mut errors = self.discovery_errors.clone();
        errors.extend(self.save_error.iter().cloned());
        errors.extend(self.manager.mods.iter().filter_map(|m| {
            m.load_error
                .as_ref()
                .map(|err| format!("{}: {err}", m.package.manifest.id))
        }));
        errors.extend_from_slice(self.runtime.errors());
        errors.extend_from_slice(&self.bindings.borrow().errors);
        ModHostReport {
            mods_discovered: self.manager.mods.len(),
            mods_enabled: self.manager.mods.iter().filter(|m| m.enabled).count(),
            wasm_active: self.runtime.active_count(),
            items_injected,
            recipes_injected,
            npcs_injected,
            errors,
        }
    }

    pub fn sync_workshop_ui(&self, workshop: &mut WorkshopState) {
        workshop.mod_packs = self
            .manager
            .mods
            .iter()
            .map(|m| {
                let manifest = &m.package.manifest;
                WorkshopPack {
                    name: format!("{} v{}", manifest.name, manifest.version),
                    enabled: m.enabled,
                }
            })
            .collect();
    }

    /// Author and extended description for the selected Workshop mod row.
    pub fn workshop_details(&self, index: usize) -> Option<(&str, String)> {
        let m = self.manager.mods.get(index)?;
        let manifest = &m.package.manifest;
        let badge = if m.package.wasm_bytes.is_some() {
            "[Wasm] "
        } else {
            ""
        };
        let mut description = format!(
            "{badge}{} ({} items, {} recipes, {} NPCs)",
            manifest.description,
            manifest.items.len(),
            manifest.recipes.len(),
            manifest.npcs.len(),
        );
        let runtime_error = self
            .runtime
            .errors()
            .iter()
            .rev()
            .find_map(|err| err.strip_prefix(&manifest.id)?.strip_prefix(' '));
        if let Some(error) = m.load_error.as_deref().or(runtime_error) {
            description.push_str(" — ");
            description.push_str(error);
        }
        Some((&manifest.author, description))
    }

    fn persist_and_rebuild(&mut self) {
        self.save_error = self
            .manager
            .save_enabled_state()
            .err()
            .map(|err| format!("enabled.json: {err}"));
        self.rebuild_runtime();
    }

    pub fn toggle_mod_at(&mut self, index: usize) -> Option<bool> {
        let id = self.manager.mods.get(index)?.package.manifest.id.clone();
        let enabled = self.manager.toggle_enabled(&id)?;
        self.persist_and_rebuild();
        Some(enabled)
    }

    pub fn move_mod_priority(&mut self, index: usize, delta: i32) -> bool {
        let Some(m) = self.manager.mods.get(index) else {
            return false;
        };
        if !self
            .manager
            .move_priority(&m.package.manifest.id.clone(), delta)
        {
            return false;
        }
        self.persist_and_rebuild();
        true
    }

    pub fn item_icon_fallback(&self, item_id: u16) -> Option<u16> {
        Some(
            self.manager
                .registry
                .item_def(self.runtime_item_id(item_id))?
                .1
                .icon_vanilla_fallback,
        )
    }

    pub fn item_display_name(&self, item_id: u16) -> Option<&str> {
        Some(
            &self
                .manager
                .registry
                .item_def(self.runtime_item_id(item_id))?
                .1
                .name,
        )
    }

    pub fn item_tooltip_text(&self, item_id: u16) -> Option<&str> {
        Some(
            &self
                .manager
                .registry
                .item_def(self.runtime_item_id(item_id))?
                .1
                .tooltip,
        )
    }

    pub fn execute_commands(
        &mut self,
        commands: Vec<ModHostCommand>,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) {
        use ModHostCommand::*;
        for command in commands {
            match command {
                ChatMessage { text, color, .. } => {
                    self.last_chat_log.push((text.clone(), color));
                    chat_out.push((text, color));
                }
                Log { mod_id, message } => self.log.push((mod_id, message)),
                PlaySound { sound_id } => self.sound_requests.push(sound_id),
                GivePlayerItem { item_id, stack } => {
                    if let Some(item) = self.stack(session, item_id, stack)
                        && let Some(left) = session.player.inventory.pickup_item(item)
                    {
                        drop_stack(session, session.player.body.position, left);
                    }
                }
                SpawnItem {
                    item_id,
                    stack,
                    world_x,
                    world_y,
                } => {
                    if let Some(item) = self.stack(session, item_id, stack)
                        && in_world(session, world_x, world_y)
                    {
                        drop_stack(session, Vec2::new(world_x, world_y), item);
                    }
                }
                AddBuff { buff_id, ticks } => {
                    if let Ok(id) = BuffId::new(buff_id) {
                        session.player.buffs.add(id, ticks);
                    }
                }
                SpawnNpc {
                    npc_id,
                    world_x,
                    world_y,
                } => {
                    if let Some(id) = self.npc_id(npc_id)
                        && in_world(session, world_x, world_y)
                    {
                        spawn_npc(session, id, Vec2::new(world_x, world_y));
                    }
                }
                SpawnProjectile {
                    proj_id,
                    x,
                    y,
                    vx,
                    vy,
                    damage,
                } => {
                    if let Ok(id) = ProjId::new(proj_id)
                        && in_world(session, x, y)
                        && vx.is_finite()
                        && vy.is_finite()
                    {
                        let mut shot = Projectile::new(
                            id,
                            ProjAiStyle::Bullet,
                            0,
                            Vec2::new(x, y),
                            Vec2::new(vx, vy),
                            damage.max(0),
                        );
                        if let Some(def) = session.catalog().and_then(|c| c.proj(id)) {
                            shot.ai_style = ProjAiStyle::from_u16(def.ai_style);
                            shot.width = def.width;
                            shot.height = def.height;
                            shot.penetrate = def.penetrate;
                            shot.time_left = def.time_left;
                            shot.tile_collide = def.tile_collide;
                            shot.friendly = def.friendly;
                            shot.hostile = def.hostile;
                        }
                        session.projectiles.spawn(shot);
                    }
                }
                SetTile { tx, ty, tile_id } => {
                    let pos = IVec2::new(tx, ty);
                    if tile_id < 0 {
                        session.world.clear_tile(pos);
                    } else if let Ok(raw) = u16::try_from(tile_id)
                        && let Ok(id) = TileId::new(raw)
                    {
                        session.world.set_tile(pos, id);
                    }
                }
                HealPlayer { amount } => {
                    let vitals = &mut session.player.vitals;
                    vitals.life = vitals
                        .life
                        .saturating_add(amount.max(0))
                        .min(vitals.max_life);
                }
            }
        }
        // A guest can emit diagnostics every tick, even without an audio sink.
        const HISTORY: usize = 128;
        self.last_chat_log
            .drain(..self.last_chat_log.len().saturating_sub(HISTORY));
        self.log.drain(..self.log.len().saturating_sub(HISTORY));
        self.sound_requests
            .drain(..self.sound_requests.len().saturating_sub(HISTORY));
    }

    fn stack(&self, session: &GameSession, raw: u16, count: u16) -> Option<ItemStack> {
        if count == 0 || raw == 0 {
            return None;
        }
        let id = self.item_id(raw)?;
        let max = session
            .catalog()
            .and_then(|c| c.item(id))
            .map(|d| d.max_stack)
            .or_else(|| {
                self.manager
                    .registry
                    .item_def(raw)
                    .map(|(_, d)| d.max_stack)
            })
            .unwrap_or(999);
        Some(ItemStack::new(id, count, max.max(1)))
    }

    /// Hooks share a read-only view for one invocation. Mutations are applied
    /// only after the runtime has finished reading the world.
    fn dispatch(
        &mut self,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
        hook: impl FnOnce(&mut ModRuntime, &ModWorldView<'_>) -> Vec<ModHostCommand>,
    ) -> bool {
        if !self.pending_load.is_empty() {
            let commands = std::mem::take(&mut self.pending_load);
            self.execute_commands(commands, session, chat_out);
        }
        let read = |tx, ty| {
            session
                .world
                .get(IVec2::new(tx, ty))
                .and_then(|cell| cell.active)
                .map_or(-1, |id| i32::from(id.get()))
        };
        let player = &session.player;
        let view = ModWorldView {
            tick: session.tick,
            world_time: session.events.time as f32,
            is_day: session.events.day_time,
            player_x: player.body.position.x,
            player_y: player.body.position.y,
            player_life: player.vitals.life,
            player_max_life: player.vitals.max_life,
            tile_reader: Some(&read),
        };
        let commands = hook(&mut self.runtime, &view);
        if commands.is_empty() {
            return false;
        }
        self.execute_commands(commands, session, chat_out);
        true
    }

    pub fn on_world_load(
        &mut self,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) {
        self.dispatch(session, chat_out, ModRuntime::on_world_load);
    }

    pub fn on_tick(&mut self, session: &mut GameSession, chat_out: &mut Vec<(String, Color)>) {
        self.dispatch(session, chat_out, ModRuntime::on_tick);
    }

    pub fn on_player_use_item(
        &mut self,
        item_id: u16,
        x: f32,
        y: f32,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) {
        let item_id = self.runtime_item_id(item_id);
        self.dispatch(session, chat_out, |r, v| {
            r.on_player_use_item(item_id, x, y, v)
        });
    }

    pub fn on_npc_killed(
        &mut self,
        npc_id: u16,
        x: f32,
        y: f32,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) {
        let npc_id = *self
            .bindings
            .borrow()
            .npc_raw
            .get(&npc_id)
            .unwrap_or(&npc_id);
        self.dispatch(session, chat_out, |r, v| r.on_npc_killed(npc_id, x, y, v));
    }

    pub fn on_tile_mined(
        &mut self,
        tile_id: u16,
        tx: i32,
        ty: i32,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) {
        self.dispatch(session, chat_out, |r, v| {
            r.on_tile_mined(tile_id, tx, ty, v)
        });
    }

    /// A slash command is handled when a guest emits at least one command.
    pub fn try_chat_command(
        &mut self,
        raw_text: &str,
        session: &mut GameSession,
        chat_out: &mut Vec<(String, Color)>,
    ) -> bool {
        let Some(body) = raw_text.trim().strip_prefix('/') else {
            return false;
        };
        let (cmd, args) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let args = args.trim_start();
        // Stay inside the ABI's shared command buffer, including both NULs.
        if cmd.is_empty() || cmd.len() + args.len() > 4094 {
            return false;
        }
        self.dispatch(session, chat_out, |r, v| r.on_chat_command(cmd, args, v))
    }
}

fn in_world(session: &GameSession, x: f32, y: f32) -> bool {
    use tr_sim::tiles::TILE_SIZE_F32;
    (0.0..session.world.width() as f32 * TILE_SIZE_F32).contains(&x)
        && (0.0..session.world.height() as f32 * TILE_SIZE_F32).contains(&y)
}

fn drop_stack(session: &mut GameSession, position: Vec2, mut item: ItemStack) {
    while item.stack > 0 {
        let stack = item.stack.min(item.max_stack);
        if !session
            .dropped_items
            .spawn(position, Vec2::ZERO, ItemStack { stack, ..item })
        {
            break;
        }
        item.stack -= stack;
    }
}

fn spawn_npc(session: &mut GameSession, id: NpcId, position: Vec2) {
    let mut template = vanilla_template(id);
    if let Some(def) = session.catalog().and_then(|c| c.npc(id)) {
        template.id = id;
        template.ai_style = match def.ai_style {
            1 => NpcAiStyle::Slime,
            2 => NpcAiStyle::DemonEye,
            3 => NpcAiStyle::Fighter,
            4 => NpcAiStyle::EyeOfCthulhu,
            5 => NpcAiStyle::Flying,
            6 => NpcAiStyle::Worm,
            7 => NpcAiStyle::TownNpc,
            8 => NpcAiStyle::Caster,
            11 => NpcAiStyle::SkeletronHead,
            14 => NpcAiStyle::Bat,
            15 => NpcAiStyle::KingSlime,
            27 => NpcAiStyle::WallOfFlesh,
            43 => NpcAiStyle::QueenBee,
            other => NpcAiStyle::Custom(other),
        };
        template.width = def.width;
        template.height = def.height;
        template.life = def.life_max;
        template.damage = def.damage;
        template.defense = def.defense;
        template.friendly = def.friendly;
        template.boss = def.boss;
        template.no_gravity = def.no_gravity;
        template.no_tile_collide = def.no_tile_collide;
    }
    session.npcs.spawn(Npc::new(template, position));
}

fn item_definition(id: ItemId, item: &ModItemDef) -> ItemDef {
    let shoot = item.shoot.and_then(|id| ProjId::new(id).ok());
    let use_style =
        if item.damage_class == "melee" || item.pick > 0 || item.axe > 0 || item.hammer > 0 {
            UseStyle::Swing
        } else if shoot.is_some() {
            UseStyle::Shoot
        } else if item.consumable {
            UseStyle::DrinkLiquid
        } else if item.damage > 0 {
            UseStyle::Swing
        } else {
            UseStyle::None
        };
    ItemDef {
        id,
        max_stack: item.max_stack,
        damage: item.damage,
        knockback: item.knockback,
        crit: item.crit.clamp(i8::MIN.into(), i8::MAX.into()) as i8,
        use_time: item.use_time,
        use_animation: item.use_time,
        use_style,
        auto_reuse: item.auto_reuse,
        pick: item.pick,
        axe: item.axe,
        hammer: item.hammer,
        create_tile: None,
        place_style: 0,
        create_wall: None,
        shoot,
        shoot_speed: item.shoot_speed,
        mana: item.mana,
        heal_life: item.heal_life,
        heal_mana: item.heal_mana,
        buff_type: item.buff_id.and_then(|id| BuffId::new(id).ok()),
        buff_time: item.buff_time,
        defense: item.defense,
        accessory: item.accessory,
        consumable: item.consumable,
        value: i32::try_from(item.value_copper).unwrap_or(i32::MAX),
        rare: item.rarity,
        ammo: 0,
        use_ammo: 0,
    }
}

fn npc_definition(id: NpcId, npc: &ModNpcDef) -> NpcDef {
    let sprite = vanilla_template(NpcId::new(npc.sprite_vanilla_fallback).unwrap_or(NpcId::MIN));
    NpcDef {
        id,
        ai_style: npc.ai_style,
        width: sprite.width,
        height: sprite.height,
        life_max: npc.life_max.max(1),
        damage: npc.damage,
        defense: npc.defense,
        knockback_resist: if npc.boss { 0.0 } else { 1.0 },
        value: npc.value_copper as f32,
        boss: npc.boss,
        town_npc: npc.friendly && npc.ai_style == 7,
        friendly: npc.friendly,
        no_gravity: sprite.no_gravity,
        no_tile_collide: sprite.no_tile_collide,
    }
}

impl ActiveModHost {
    fn recipe(&self, id: u32, def: &ModRecipeDef) -> Option<Recipe> {
        let resolve = |item| self.item_id(self.manager.registry.resolve_item(item)?);
        let mut recipe = Recipe::new(id, resolve(&def.result)?, def.result_stack);
        for (item, count) in &def.ingredients {
            recipe
                .ingredients
                .push(Ingredient::new(resolve(item)?, *count));
        }
        if let Some(tile) = def.station_tile {
            recipe.required_tiles.push(TileId::new(tile).ok()?);
        }
        Some(recipe)
    }
}

// The ABI reserves IDs above the release-329 ranges. The current core ID
// constructors accept only vanilla values. Keep the translation local to a
// session and never replace a definition in a populated vanilla catalog.
#[derive(Debug, Default)]
struct SessionBindings {
    items: BTreeMap<u16, ItemId>,
    npcs: BTreeMap<u16, NpcId>,
    item_raw: BTreeMap<u16, u16>,
    npc_raw: BTreeMap<u16, u16>,
    errors: Vec<String>,
}

impl ActiveModHost {
    /// Resolve a registry ID for a session after applying the mod catalog.
    pub fn item_id(&self, raw: u16) -> Option<ItemId> {
        if raw < MOD_ITEM_ID_START {
            return ItemId::new(raw).ok();
        }
        self.manager.registry.item_def(raw)?;
        self.bindings.borrow().items.get(&raw).copied()
    }

    pub fn npc_id(&self, raw: u16) -> Option<NpcId> {
        if raw < MOD_NPC_ID_START {
            return NpcId::new(raw).ok();
        }
        self.manager.registry.npc_def(raw)?;
        self.bindings.borrow().npcs.get(&raw).copied()
    }

    fn runtime_item_id(&self, id: u16) -> u16 {
        self.bindings
            .borrow()
            .item_raw
            .get(&id)
            .copied()
            .unwrap_or(id)
    }

    /// Install definitions before dispatching gameplay hooks. Return the
    /// number of newly inserted items, recipes and NPCs respectively.
    pub fn apply_to_session(&self, session: &mut GameSession) -> (usize, usize, usize) {
        let catalog = session
            .catalog
            .get_or_insert_with(GameCatalog::starter_vanilla);
        let before = (
            catalog.items.len(),
            session.recipes.len(),
            catalog.npcs.len(),
        );
        let mut bindings = SessionBindings::default();
        let mut reserved: BTreeSet<_> = session
            .player
            .inventory
            .slots
            .iter()
            .flatten()
            .map(|s| s.item_id)
            .collect();
        for recipe in session.recipes.recipes() {
            reserved.insert(recipe.output_item);
            reserved.extend(recipe.ingredients.iter().map(|i| i.item_id));
        }
        let packages = self.manager.enabled_packages();
        for pkg in &packages {
            for recipe in &pkg.manifest.recipes {
                for item in
                    std::iter::once(&recipe.result).chain(recipe.ingredients.iter().map(|(i, _)| i))
                {
                    if let tr_mod::manifest::ItemRef::Vanilla(raw) = item
                        && let Ok(id) = ItemId::new(*raw)
                    {
                        reserved.insert(id);
                    }
                }
            }
        }
        let mut free_items = (1..=ItemId::MAX.get())
            .rev()
            .filter_map(|v| ItemId::new(v).ok());
        let mut free_npcs = (1..=NpcId::MAX.get())
            .rev()
            .filter_map(|v| NpcId::new(v).ok());
        for raw in MOD_ITEM_ID_START..=u16::MAX {
            let Some((owner, def)) = self.manager.registry.item_def(raw) else {
                break;
            };
            let Some(id) = free_items.find(|&id| match catalog.item(id) {
                Some(existing) => *existing == item_definition(id, def),
                None => !reserved.contains(&id),
            }) else {
                bindings
                    .errors
                    .push(format!("{owner}: no available item ID for {}", def.key));
                break;
            };
            if catalog.item(id).is_none() {
                catalog.items.push(item_definition(id, def));
            }
            bindings.items.insert(raw, id);
            bindings.item_raw.insert(id.get(), raw);
        }
        for raw in MOD_NPC_ID_START..=u16::MAX {
            let Some((owner, def)) = self.manager.registry.npc_def(raw) else {
                break;
            };
            let Some(id) = free_npcs.find(|&id| match catalog.npc(id) {
                Some(existing) => *existing == npc_definition(id, def),
                None => !session
                    .npcs
                    .slots
                    .iter()
                    .any(|n| n.active && n.npc_id == id),
            }) else {
                bindings
                    .errors
                    .push(format!("{owner}: no available NPC ID for {}", def.key));
                break;
            };
            if catalog.npc(id).is_none() {
                catalog.npcs.push(npc_definition(id, def));
            }
            bindings.npcs.insert(raw, id);
            bindings.npc_raw.insert(id.get(), raw);
        }
        catalog.items.sort_unstable_by_key(|d| d.id);
        catalog.npcs.sort_unstable_by_key(|d| d.id);
        self.bindings.replace(bindings);

        // Vanilla recipe numbers fit in u16. Keep mod recipes in a separate
        // range so repeats preserve the original registry's group bindings.
        let mut next = 1u32 << 16;
        let mut recipes = 0;
        for package in packages {
            for (index, def) in package.manifest.recipes.iter().enumerate() {
                let Some(mut recipe) = self.recipe(next, def) else {
                    self.bindings.borrow_mut().errors.push(format!(
                        "{}: unresolved item or station in recipe {index}",
                        package.manifest.id
                    ));
                    continue;
                };
                while session
                    .recipes
                    .recipes()
                    .iter()
                    .any(|r| r.id == next && *r != recipe)
                {
                    next += 1;
                    recipe.id = next;
                }
                if !session.recipes.recipes().contains(&recipe) {
                    session.recipes.register(recipe);
                }
                recipes += 1;
                next += 1;
            }
        }
        let bindings = self.bindings.borrow();
        self.injected
            .set((bindings.items.len(), recipes, bindings.npcs.len()));
        (
            catalog.items.len() - before.0,
            session.recipes.len() - before.1,
            catalog.npcs.len() - before.2,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save_manager::SaveManager;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tr_mod::abi::ModHostCommand::*;
    use tr_mod::wasm_vm::{CodeBuilder, ValType, WasmBuilder};
    use tr_sim::tiles::WorldTiles;
    use tr_ui::menus::WorkshopTab;

    struct Profile(SaveManager);

    impl Profile {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "tr-mod-bridge-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let saves = SaveManager::from_root(root);
            saves.ensure_dirs().unwrap();
            Self(saves)
        }

        fn load(&self) -> ActiveModHost {
            ActiveModHost::load_from_dir(self.0.mods_dir())
        }

        fn package(&self, manifest: &str, wasm: Option<&[u8]>) {
            let dir = self.0.mods_dir().join("fixture");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("mod.json"), manifest).unwrap();
            if let Some(bytes) = wasm {
                fs::write(dir.join("test.wasm"), bytes).unwrap();
            }
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    fn session() -> GameSession {
        GameSession::from_tiles(WorldTiles::new(64, 64), IVec2::new(12, 12), 16, 32, 56)
            .with_catalog(GameCatalog::starter_vanilla())
    }

    fn index(host: &ActiveModHost, id: &str) -> usize {
        host.manager
            .mods
            .iter()
            .position(|m| m.package.manifest.id == id)
            .unwrap()
    }

    #[test]
    fn install_and_apply_twice_preserves_catalog_and_recipe_requirements() {
        let profile = Profile::new();
        let host = profile.load();
        let mut game = session();
        let before = game.catalog().unwrap().items.clone();
        let start = game.recipes.len();
        assert!(
            profile
                .0
                .mods_dir()
                .join("starlight-arsenal.trmod")
                .is_file()
        );
        assert_eq!(host.apply_to_session(&mut game), (5, 3, 0));
        let catalog = game.catalog.clone();
        let recipes = game.recipes.recipes().to_vec();
        assert_eq!(host.apply_to_session(&mut game), (0, 0, 0));
        assert_eq!(game.catalog, catalog);
        assert_eq!(game.recipes.recipes(), recipes);
        let catalog = game.catalog().unwrap();
        assert!(before.iter().all(|def| catalog.item(def.id) == Some(def)));
        let sword = host.item_id(10_000).unwrap();
        let def = catalog.item(sword).unwrap();
        assert_eq!(
            (def.damage, def.use_time, def.use_style),
            (135, 16, UseStyle::Swing)
        );
        assert_eq!(host.item_display_name(10_000), Some("Starlight Greatsword"));
        assert_eq!(host.item_icon_fallback(10_000), Some(757));
        assert_eq!(host.item_icon_fallback(24), None);
        assert!(
            host.item_tooltip_text(10_000)
                .unwrap()
                .contains("twin stars")
        );
        let recipe = game.recipes.recipe(start).unwrap();
        assert_eq!(recipe.output_item, sword);
        assert_eq!(recipe.required_tiles, [TileId::new(16).unwrap()]);
        assert_eq!(
            recipe.ingredients,
            [
                Ingredient::new(ItemId::new(75).unwrap(), 15),
                Ingredient::new(ItemId::new(22).unwrap(), 12)
            ]
        );
        assert_eq!(
            host.report(),
            ModHostReport {
                mods_discovered: 2,
                mods_enabled: 2,
                wasm_active: 2,
                items_injected: 5,
                recipes_injected: 3,
                ..Default::default()
            }
        );
    }

    #[test]
    fn starlight_grants_inventory_buff_and_colored_chat() {
        let profile = Profile::new();
        let mut host = profile.load();
        let mut game = session();
        let mut chat = vec![];
        host.apply_to_session(&mut game);
        for raw in ["starlight", "/", "/unknown", "/starlights"] {
            assert!(!host.try_chat_command(raw, &mut game, &mut chat));
        }
        assert!(chat.is_empty());
        assert!(host.try_chat_command("/starlight", &mut game, &mut chat));
        assert_eq!(
            game.player
                .inventory
                .count_item(host.item_id(10_000).unwrap()),
            1
        );
        assert_eq!(
            game.player
                .inventory
                .count_item(host.item_id(10_004).unwrap()),
            5
        );
        assert_eq!(
            game.player.buffs.remaining_ticks(BuffId::new(5).unwrap()),
            Some(18_000)
        );
        assert!(chat[0].0.contains("Starlight Greatsword"));
        assert_eq!(chat[0].1, Color::rgb(100, 255, 210));
        assert_eq!(host.last_chat_log, chat);
    }

    #[test]
    fn greatsword_use_fires_two_stars_and_queues_sound() {
        let profile = Profile::new();
        let mut host = profile.load();
        let mut game = session();
        host.apply_to_session(&mut game);
        let mut chat = vec![];
        host.try_chat_command("/starlight", &mut game, &mut chat);
        let sword = host.item_id(10_000).unwrap();
        host.on_player_use_item(24, 140., 160., &mut game, &mut chat);
        assert_eq!(game.projectiles.active_count(), 0);
        host.on_player_use_item(sword.get(), 140., 160., &mut game, &mut chat);
        assert_eq!(game.projectiles.active_count(), 2);
        for (shot, vy) in game
            .projectiles
            .iter()
            .filter(|p| p.active)
            .zip([-2.5, 2.5])
        {
            assert_eq!(shot.position, Vec2::new(140., 160.));
            assert_eq!(shot.velocity, Vec2::new(10., vy));
            assert_eq!((shot.proj_id.get(), shot.damage), (12, 135));
        }
        assert_eq!(host.sound_requests, [1]);
    }

    #[test]
    fn veinminer_reads_only_adjacent_matching_copper_and_handles_world_edge() {
        let profile = Profile::new();
        let mut host = profile.load();
        let mut game = session();
        let copper = TileId::new(7).unwrap();
        let iron = TileId::new(6).unwrap();
        let ore = [IVec2::new(0, 1), IVec2::new(1, 0), IVec2::new(1, 2)];
        for pos in ore {
            game.world.set_tile(pos, copper);
        }
        game.world.set_tile(IVec2::new(2, 1), iron);
        game.world.set_tile(IVec2::new(0, 0), copper);
        host.on_tile_mined(7, 1, 1, &mut game, &mut vec![]);
        for pos in ore {
            assert_eq!(game.world.get(pos).unwrap().active, None);
        }
        assert_eq!(game.world.get(IVec2::new(2, 1)).unwrap().active, Some(iron));
        assert_eq!(
            game.world.get(IVec2::new(0, 0)).unwrap().active,
            Some(copper)
        );
        host.on_tile_mined(7, 0, 1, &mut game, &mut vec![]);
        assert_eq!(game.world.get(IVec2::new(0, 0)).unwrap().active, None);
        assert!(host.report().errors.is_empty());
    }

    #[test]
    fn workshop_toggle_and_priority_survive_reload_and_change_hook_order() {
        let profile = Profile::new();
        let mut host = profile.load();
        let mut game = session();
        let mut workshop = WorkshopState {
            tab: WorkshopTab::ModPacks,
            ..Default::default()
        };
        workshop.resource_packs.push(WorkshopPack {
            name: "Texture".into(),
            enabled: true,
        });
        host.sync_workshop_ui(&mut workshop);
        let i = index(&host, "starlight-arsenal");
        assert_eq!(workshop.packs()[i].name, "Starlight Arsenal v1.0.0");
        let (author, details) = host.workshop_details(i).unwrap();
        assert!(!author.is_empty() && details.contains("[Wasm]") && details.contains("5 items"));
        assert_eq!(host.toggle_mod_at(i), Some(false));
        host.sync_workshop_ui(&mut workshop);
        assert!(!workshop.packs()[i].enabled);
        assert!(workshop.resource_packs[0].enabled);
        assert_eq!(host.reload().wasm_active, 1);
        assert!(!host.try_chat_command("/starlight", &mut game, &mut vec![]));
        assert_eq!(host.toggle_mod_at(i), Some(true));
        assert!(host.move_mod_priority(i, -1));
        assert_eq!(host.reload().wasm_active, 2);
        assert_eq!(index(&host, "starlight-arsenal"), 0);
        let mut chat = vec![];
        host.on_world_load(&mut game, &mut chat);
        assert!(chat[0].0.contains("Starlight"));
        assert!(chat[1].0.contains("VeinMiner"));
        assert_eq!(host.toggle_mod_at(99), None);
        assert!(!host.move_mod_priority(0, -1));
        assert!(!host.move_mod_priority(99, 1));
    }

    #[test]
    fn boss_death_drops_the_registered_elixir_at_the_kill_location() {
        let profile = Profile::new();
        let mut host = profile.load();
        let mut game = session();
        host.apply_to_session(&mut game);
        host.on_npc_killed(1, 500., 320., &mut game, &mut vec![]);
        assert_eq!(game.dropped_items.active_count(), 0);
        host.on_npc_killed(4, 500., 320., &mut game, &mut vec![]);
        assert_eq!(game.dropped_items.active_count(), 1);
        let drop = &game.dropped_items.items[0];
        assert_eq!(
            drop.stack,
            ItemStack::new(host.item_id(10_004).unwrap(), 2, 30)
        );
        assert_eq!(drop.position, Vec2::new(500., 320.));
    }

    #[test]
    fn folder_package_crafts_from_another_mod_and_spawns_custom_npc() {
        let profile = Profile::new();
        profile.package(
            r#"{
            "id":"extra","dependencies":["starlight-arsenal"],
            "items":[{"key":"dust","name":"Dust","max_stack":99}],
            "recipes":[{"result":"extra:dust","result_stack":3,
                "ingredients":[["starlight-arsenal:starlight_elixir",2],[75,1]]}],
            "npcs":[{"key":"visitor","life_max":270,"friendly":true,"ai_style":7,"defense":12}]
        }"#,
            None,
        );
        let mut host = profile.load();
        let mut game = session();
        assert_eq!(host.apply_to_session(&mut game), (6, 4, 1));
        assert_eq!(host.apply_to_session(&mut game), (0, 0, 0));
        let dust = host
            .item_id(host.manager.registry.item_id("extra", "dust").unwrap())
            .unwrap();
        let visitor = host.manager.registry.npc_id("extra", "visitor").unwrap();
        let npc = host.npc_id(visitor).unwrap();
        assert!(game.catalog().unwrap().npc(npc).unwrap().town_npc);
        assert!(host.try_chat_command("/starlight", &mut game, &mut vec![]));
        host.execute_commands(
            vec![
                GivePlayerItem {
                    item_id: 75,
                    stack: 1,
                },
                SpawnNpc {
                    npc_id: visitor,
                    world_x: 120.,
                    world_y: 150.,
                },
            ],
            &mut game,
            &mut vec![],
        );
        assert_eq!(game.craft(game.recipes.len() - 1), Some((dust, 3)));
        assert_eq!(game.player.inventory.count_item(dust), 3);
        assert_eq!(
            game.player
                .inventory
                .count_item(host.item_id(10_004).unwrap()),
            3
        );
        let spawned = game.npcs.get(0).unwrap();
        assert_eq!(
            (spawned.npc_id, spawned.life, spawned.defense),
            (npc, 270, 12)
        );
        assert_eq!(spawned.ai_style, NpcAiStyle::TownNpc);
        assert!(spawned.friendly);
        assert_eq!(
            host.toggle_mod_at(index(&host, "starlight-arsenal")),
            Some(false)
        );
        assert!(
            host.report()
                .errors
                .iter()
                .any(|s| s.contains("disabled dependency"))
        );
    }

    #[test]
    fn wasm_initializer_runs_once_and_tick_observes_live_session() {
        use ValType::{F32, I32, I64};
        let profile = Profile::new();
        let mut b = WasmBuilder::new();
        let mut import = |name, args: &[ValType], results: &[ValType]| {
            let ty = b.add_type(args, results);
            b.add_import_func("tr_mod", name, ty)
        };
        let heal = import("tr_heal_player", &[I32], &[]);
        let x = import("tr_get_player_x", &[], &[F32]);
        let y = import("tr_get_player_y", &[], &[F32]);
        let tick = import("tr_world_tick", &[], &[I64]);
        let life = import("tr_get_player_life", &[], &[I32]);
        let spawn = import("tr_spawn_item", &[I32, I32, F32, F32], &[]);
        let day = import("tr_is_day", &[], &[I32]);
        let time = import("tr_world_time", &[], &[F32]);
        let buff = import("tr_add_buff", &[I32, I32], &[]);
        let ty = b.add_type([], []);
        b.add_func(
            ty,
            [],
            CodeBuilder::new().i32_const(5).call(heal),
            "on_load",
        );
        b.add_func(
            ty,
            [],
            CodeBuilder::new()
                .call(day)
                .if_void()
                .call(tick)
                .i32_wrap_i64()
                .call(life)
                .call(x)
                .call(y)
                .call(spawn)
                .else_()
                .i32_const(5)
                .call(time)
                .op(0xa8)
                .call(buff)
                .end(),
            "on_tick",
        );
        let mut host = profile.load();
        profile.package(
            r#"{"id":"tick","wasm_entry":"test.wasm"}"#,
            Some(&b.finish()),
        );
        assert_eq!(host.reload().wasm_active, 3);
        let mut game = session();
        game.player.vitals.life = 40;
        game.tick = 75;
        game.events.day_time = true;
        host.on_tick(&mut game, &mut vec![]);
        let drop = &game.dropped_items.items[0];
        assert_eq!(drop.position, game.player.body.position);
        assert_eq!((drop.stack.item_id.get(), drop.stack.stack), (75, 45));
        game.events.day_time = false;
        game.events.time = 122.5;
        host.on_tick(&mut game, &mut vec![]);
        assert_eq!(game.player.vitals.life, 45);
        assert_eq!(
            game.player.buffs.remaining_ticks(BuffId::new(5).unwrap()),
            Some(122)
        );
        assert!(host.report().errors.is_empty());
    }

    #[test]
    fn invalid_commands_do_not_wrap_ids_heal_past_max_or_damage_tiles() {
        let mut game = session();
        let mut host = ActiveModHost::default();
        game.player.vitals.life = 1;
        host.execute_commands(
            vec![
                SetTile {
                    tx: 3,
                    ty: 4,
                    tile_id: 7,
                },
                SetTile {
                    tx: 3,
                    ty: 4,
                    tile_id: 65_537,
                },
                SetTile {
                    tx: -1,
                    ty: 4,
                    tile_id: 1,
                },
                SpawnNpc {
                    npc_id: u16::MAX,
                    world_x: 8.,
                    world_y: 8.,
                },
                SpawnItem {
                    item_id: 1,
                    stack: 10,
                    world_x: f32::NAN,
                    world_y: 8.,
                },
                HealPlayer { amount: i32::MAX },
                HealPlayer { amount: -1 },
                Log {
                    mod_id: "fixture".into(),
                    message: "loaded".into(),
                },
            ],
            &mut game,
            &mut vec![],
        );
        assert_eq!(game.player.vitals.life, game.player.vitals.max_life);
        assert_eq!(
            game.world.get(IVec2::new(3, 4)).unwrap().active,
            TileId::new(7).ok()
        );
        assert_eq!(game.dropped_items.active_count(), 0);
        assert_eq!(game.npcs.active_count(), 0);
        assert_eq!(host.log, [("fixture".into(), "loaded".into())]);
    }

    #[test]
    fn failed_package_and_wasm_are_reported_without_disabling_healthy_hooks() {
        let profile = Profile::new();
        fs::write(profile.0.mods_dir().join("bad.trmod"), b"invalid").unwrap();
        profile.package(r#"{"id":"broken","wasm_entry":"test.wasm"}"#, Some(b"bad"));
        let mut host = profile.load();
        let report = host.report();
        assert_eq!(report.wasm_active, 2);
        assert!(report.errors.iter().any(|s| s.contains("bad.trmod")));
        assert!(
            host.workshop_details(index(&host, "broken"))
                .unwrap()
                .1
                .contains("load/on_load")
        );
        assert!(host.try_chat_command("/mods extra args", &mut session(), &mut vec![]));
        fs::remove_file(profile.0.mods_dir().join("bad.trmod")).unwrap();
        profile.package(r#"{"id":"broken"}"#, None);
        assert!(host.reload().errors.is_empty());
    }
}
