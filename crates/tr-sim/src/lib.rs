//! Deterministic, headless simulation. Inputs are explicit commands, initial
//! state, catalog data, and random streams. The caller advances the tick.
//! Keep wall clocks, OS I/O, graphics, and windowing outside this crate.
//!
//! These modules are ownership boundaries. No simulation runs yet.
#![no_std]

extern crate alloc;

pub mod achievements;
pub mod ai_styles;
pub mod bosses;
pub mod catalog;
pub mod combat;
pub mod events;
pub mod fishing;
pub mod framing;
pub mod furniture;
pub mod hardmode;
pub mod invasions;
pub mod inventory;
pub mod item_behaviors;
pub mod lighting;
pub mod liquids;
pub mod loot;
pub mod mounts_pets;
pub mod npc;
pub mod npc_dialogue;
pub mod npc_frames;
pub mod particles;
pub mod physics;
pub mod player;
pub mod player_anim;
pub mod projectile;
pub mod recipes;
pub mod session;
pub mod shimmer;
pub mod spawner;
pub mod structures;
pub mod tiles;
pub mod town;
pub mod wiring;
pub mod worldgen;
