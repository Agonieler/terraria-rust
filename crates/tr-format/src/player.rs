//! Release 329 player files. The modeled portion ends after the per-world
//! spawn points. Later records, including alternate loadouts, stay opaque.
//!
//! The fixed game key and IV are for format interoperability only. CBC
//! provides no authentication and this implementation is not constant time.
mod aes;

use crate::binary::{Metadata, Wire, invalid};
use std::io::Result;

const KIND: u8 = 3;
// UTF-16LE encoding of the standard player file passphrase.
const KEY: [u8; 16] = *b"h\x003\x00y\x00_\x00g\x00U\x00y\x00Z\x00";

/// Encode plaintext with the game's AES-128-CBC and PKCS#7 padding.
pub fn encrypt(plain: &[u8]) -> Vec<u8> {
    let cipher = aes::Aes128::new(KEY);
    let mut bytes = plain.to_vec();
    let pad = 16 - bytes.len() % 16;
    bytes.resize(bytes.len() + pad, pad as u8);
    let mut previous = KEY;
    for chunk in bytes.chunks_exact_mut(16) {
        for (byte, iv) in chunk.iter_mut().zip(previous) {
            *byte ^= iv;
        }
        previous = cipher.encrypt(chunk.try_into().unwrap());
        chunk.copy_from_slice(&previous);
    }
    bytes
}

/// Decode a player file to plaintext, checking block length and padding.
pub fn decrypt(encrypted: &[u8]) -> Result<Vec<u8>> {
    if encrypted.is_empty() || encrypted.len() % 16 != 0 {
        return Err(invalid("invalid player ciphertext length"));
    }
    let cipher = aes::Aes128::new(KEY);
    let mut bytes = Vec::with_capacity(encrypted.len());
    let mut previous = KEY;
    for chunk in encrypted.chunks_exact(16) {
        let block = chunk.try_into().unwrap();
        let plain = cipher.decrypt(block);
        bytes.extend(plain.into_iter().zip(previous).map(|(a, b)| a ^ b));
        previous = block;
    }
    let pad = bytes[bytes.len() - 1];
    if !(1..=16).contains(&pad)
        || bytes[bytes.len() - pad as usize..]
            .iter()
            .any(|&b| b != pad)
    {
        return Err(invalid("invalid player padding"));
    }
    bytes.truncate(bytes.len() - pad as usize);
    Ok(bytes)
}

const MAX_SPAWNS: usize = 200;

record!(Appearance {
    hair_style: i32,
    hair_dye: u8,
    team: u8,
    /// Packed visibility masks, including unused high bits.
    hidden_accessories: u16,
    hidden_equipment: u8,
    skin_variant: u8,
});

record!(Stats {
    life: i32,
    max_life: i32,
    mana: i32,
    max_mana: i32,
    demon_heart: bool,
    biome_torches: bool,
    biome_torches_enabled: bool,
    artisan_loaf: bool,
    /// Added in release 324. Its meaning is unverified.
    extra_upgrade: bool,
    vital_crystal: bool,
    aegis_fruit: bool,
    arcane_crystal: bool,
    galaxy_pearl: bool,
    gummy_worm: bool,
    ambrosia: bool,
    defeated_old_ones_army: bool,
    tax_money: i32,
    pve_deaths: i32,
    pvp_deaths: i32,
});

record!(Colors {
    hair: [u8; 3],
    skin: [u8; 3],
    eyes: [u8; 3],
    shirt: [u8; 3],
    undershirt: [u8; 3],
    pants: [u8; 3],
    shoes: [u8; 3],
});

// Release 329 has four different slot layouts. Even empty slots occupy
// their full width, and the active loadout has favorites but no stacks.
record!(EquippedItem {
    item_id: i32,
    prefix: u8,
    favorite: bool,
});
impl Copy for EquippedItem {}

record!(Loadout {
    /// Armor followed by accessories. The same order applies to vanity and dyes.
    worn: [EquippedItem; 10],
    vanity: [EquippedItem; 10],
    dyes: [EquippedItem; 10],
});

record!(InventoryItem {
    item_id: i32,
    stack: i32,
    prefix: u8,
    favorite: bool,
});
impl Copy for InventoryItem {}

record!(EquipmentItem {
    item_id: i32,
    prefix: u8,
});
impl Copy for EquipmentItem {}

record!(EquipmentSlot {
    item: EquipmentItem,
    dye: EquipmentItem,
});
impl Copy for EquipmentSlot {}

record!(BankItem {
    item_id: i32,
    stack: i32,
    prefix: u8,
});
impl Copy for BankItem {}

record!(Buff { id: i32, time: i32 });
impl Copy for Buff {}

record!(SpawnPoint {
    x: i32,
    y: i32,
    world_id: i32,
    world_name: String,
});

/// A release 329 player. The release, magic and file type are validated
/// on read and fixed on write. Metadata retains all 64 favorite flag bits.
/// An empty default tail is useful for tests. Editing an existing file
/// retains the additional records required by the game.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerFile {
    pub metadata: Metadata,
    pub name: String,
    pub difficulty: u8,
    /// Number of 100 ns intervals played.
    pub play_time_ticks: i64,
    pub appearance: Appearance,
    pub stats: Stats,
    pub colors: Colors,
    pub active_loadout: Loadout,
    /// 50 regular slots, four coin slots, then four ammunition slots.
    pub inventory: [InventoryItem; 58],
    pub equipment: [EquipmentSlot; 5],
    pub piggy_bank: [BankItem; 40],
    pub safe: [BankItem; 40],
    pub defenders_forge: [BankItem; 40],
    pub void_vault: [InventoryItem; 40],
    pub void_vault_flags: u8,
    pub buffs: [Buff; 44],
    pub spawn_points: Vec<SpawnPoint>,
    pub raw_tail: Vec<u8>,
}

/// Retain the original name for callers of the encrypted codec.
pub type Player = PlayerFile;

impl Default for PlayerFile {
    fn default() -> Self {
        Self {
            metadata: Metadata::default(),
            name: String::new(),
            difficulty: 0,
            play_time_ticks: 0,
            appearance: Appearance::default(),
            stats: Stats::default(),
            colors: Colors::default(),
            active_loadout: Loadout::default(),
            inventory: [InventoryItem::default(); 58],
            equipment: [EquipmentSlot::default(); 5],
            piggy_bank: [BankItem::default(); 40],
            safe: [BankItem::default(); 40],
            defenders_forge: [BankItem::default(); 40],
            void_vault: [InventoryItem::default(); 40],
            void_vault_flags: 0,
            buffs: [Buff::default(); 44],
            spawn_points: Vec::new(),
            raw_tail: Vec::new(),
        }
    }
}

impl PlayerFile {
    /// Decrypt and parse an on-disk .plr file.
    pub fn decode(encrypted: &[u8]) -> Result<Self> {
        Self::decode_plaintext(&decrypt(encrypted)?)
    }

    /// Serialize and encrypt an on-disk .plr file.
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(encrypt(&self.encode_plaintext()?))
    }

    /// Parse unpadded plaintext, starting with the release number.
    pub fn decode_plaintext(mut input: &[u8]) -> Result<Self> {
        let mut player = Self {
            metadata: Metadata::decode(&mut input, KIND)?,
            name: Wire::read(&mut input)?,
            difficulty: Wire::read(&mut input)?,
            play_time_ticks: Wire::read(&mut input)?,
            appearance: Wire::read(&mut input)?,
            stats: Wire::read(&mut input)?,
            colors: Wire::read(&mut input)?,
            active_loadout: Wire::read(&mut input)?,
            inventory: Wire::read(&mut input)?,
            equipment: Wire::read(&mut input)?,
            piggy_bank: Wire::read(&mut input)?,
            safe: Wire::read(&mut input)?,
            defenders_forge: Wire::read(&mut input)?,
            void_vault: Wire::read(&mut input)?,
            void_vault_flags: Wire::read(&mut input)?,
            buffs: Wire::read(&mut input)?,
            spawn_points: Vec::new(),
            raw_tail: Vec::new(),
        };
        // A full table has no empty slot for the -1 sentinel.
        for _ in 0..MAX_SPAWNS {
            if input.starts_with(&(-1_i32).to_le_bytes()) {
                input = &input[4..];
                break;
            }
            player.spawn_points.push(SpawnPoint::read(&mut input)?);
        }
        player.raw_tail = input.to_vec();
        Ok(player)
    }

    /// Serialize without encryption or padding.
    pub fn encode_plaintext(&self) -> Result<Vec<u8>> {
        if self.spawn_points.len() > MAX_SPAWNS || self.spawn_points.iter().any(|p| p.x == -1) {
            return Err(invalid("invalid player spawn table"));
        }
        let mut out = Vec::new();
        self.metadata.encode(&mut out, KIND)?;
        self.name.write(&mut out)?;
        self.difficulty.write(&mut out)?;
        self.play_time_ticks.write(&mut out)?;
        self.appearance.write(&mut out)?;
        self.stats.write(&mut out)?;
        self.colors.write(&mut out)?;
        self.active_loadout.write(&mut out)?;
        self.inventory.write(&mut out)?;
        self.equipment.write(&mut out)?;
        self.piggy_bank.write(&mut out)?;
        self.safe.write(&mut out)?;
        self.defenders_forge.write(&mut out)?;
        self.void_vault.write(&mut out)?;
        self.void_vault_flags.write(&mut out)?;
        self.buffs.write(&mut out)?;
        for point in &self.spawn_points {
            point.write(&mut out)?;
        }
        if self.spawn_points.len() < MAX_SPAWNS {
            (-1_i32).write(&mut out)?;
        }
        out.extend_from_slice(&self.raw_tail);
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
