//! Checks for simulation inputs and observable state.
use std::io;
use tr_core::{
    BUFF_COUNT, CUR_RELEASE, ITEM_COUNT, NPC_COUNT, PROJECTILE_COUNT, TILE_COUNT, VERSION,
    WALL_COUNT,
};
use tr_sim::catalog::GameCatalog;
pub use tr_sim::tiles::TileGrid;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Check a complete local release catalog. Sparse catalogs are valid for the
/// codec but cannot establish that the exporter visited every ID.
pub fn verify_catalog(bytes: &[u8]) -> io::Result<String> {
    let c = GameCatalog::from_bytes(bytes).map_err(|err| invalid(err.to_string()))?;
    let sections = [
        ("tiles", c.tiles.len(), TILE_COUNT),
        ("walls", c.walls.len(), WALL_COUNT),
        ("items", c.items.len(), ITEM_COUNT),
        ("npcs", c.npcs.len(), NPC_COUNT),
        ("projectiles", c.projectiles.len(), PROJECTILE_COUNT),
        ("buffs", c.buffs.len(), BUFF_COUNT),
    ];
    let mut report = format!("Terraria {VERSION} release {CUR_RELEASE}\n");
    for (name, actual, expected) in sections {
        if actual != expected {
            return Err(invalid(format!("expected {expected} {name}, got {actual}")));
        }
        report.push_str(&format!("{name}={actual} "));
    }
    report.pop();
    report.push('\n');

    // The decoder checks ascending, unique, in-range IDs. With full counts
    // every index below is therefore the corresponding release ID.
    let dirt = &c.items[2];
    let pick = &c.items[3509];
    let torch = &c.items[8];
    let zenith = &c.items[4956];
    let slime = &c.npcs[1];
    let eye = &c.npcs[4];
    let moon = &c.npcs[398];

    if dirt.create_tile != Some(c.tiles[0].id) || !c.tiles[0].solid || !dirt.consumable {
        return Err(invalid("Dirt Block (2) must place solid tile 0"));
    }
    if pick.pick != 35 || pick.damage <= 0 || pick.use_time == 0 {
        return Err(invalid("unexpected Copper Pickaxe (3509) defaults"));
    }
    if torch.create_tile != Some(c.tiles[4].id) || !c.tiles[4].frame_important || !torch.consumable
    {
        return Err(invalid("Torch (8) must place frame-important tile 4"));
    }
    if zenith.shoot != Some(c.projectiles[933].id)
        || !zenith.auto_reuse
        || zenith.damage != 190
        || !c.projectiles[933].friendly
    {
        return Err(invalid(
            "unexpected Zenith (4956) or projectile 933 defaults",
        ));
    }
    // Green Slime is a negative network variant. Its distinct stats cannot
    // occupy a u16 NPC slot. The exporter checks the variant itself.
    if slime.ai_style != 1 || slime.boss || slime.friendly || slime.life_max != 25 {
        return Err(invalid("unexpected Green Slime base type (Blue Slime, 1)"));
    }
    if !eye.boss || eye.ai_style != 4 || eye.life_max != 2800 {
        return Err(invalid("unexpected Eye of Cthulhu (4) defaults"));
    }
    if !moon.boss || !moon.no_gravity || moon.life_max != 50_000 {
        return Err(invalid("unexpected Moon Lord core (398) defaults"));
    }

    let encoded = c.to_bytes();
    if encoded != bytes {
        let offset = encoded
            .iter()
            .zip(bytes)
            .position(|(a, b)| a != b)
            .unwrap_or(encoded.len().min(bytes.len()));
        return Err(invalid(format!(
            "catalog round-trip differs at byte {offset}"
        )));
    }
    report.push_str(&format!(
        "Dirt Block (2) places tile 0, stack {}\n\
         Copper Pickaxe (3509) power {}, damage {}\n\
         Torch (8) places tile 4, light {:?}\n\
         Zenith (4956) damage {}, projectile 933\n\
         Green Slime (-3) base type checked (Blue Slime 1, AI {}). Variant stats are JSON-only.\n\
         Eye of Cthulhu (4) life {}\n\
         Moon Lord core (398) life {}\n\
         Byte-for-byte identical round-trip ({} bytes)\n",
        dirt.max_stack,
        pick.pick,
        pick.damage,
        c.tiles[4].light_rgb,
        zenith.damage,
        slime.ai_style,
        eye.life_max,
        moon.life_max,
        bytes.len()
    ));
    Ok(report)
}

/// Verify the release 329 snapshot against independently observed recipe rows.
pub fn verify_recipes(bytes: &[u8]) -> io::Result<String> {
    use tr_sim::recipes::{VanillaRecipeBook, VanillaRecipeFlags as Flags};

    let book = VanillaRecipeBook::decode_binary(bytes).map_err(invalid)?;
    let groups = book.groups();
    let rows = book.recipes();
    if groups.len() != 34 || rows.len() != 3603 {
        return Err(invalid(format!(
            "expected 34 groups and 3603 recipes, got {} and {}",
            groups.len(),
            rows.len()
        )));
    }
    if groups.iter().enumerate().any(|(i, g)| g.id != i as i32)
        || rows.iter().enumerate().any(|(i, r)| usize::from(r.id) != i)
    {
        return Err(invalid(
            "expected contiguous release 329 group and recipe IDs",
        ));
    }
    let encoded = book.encode_binary();
    if encoded != bytes {
        let offset = encoded
            .iter()
            .zip(bytes)
            .position(|(a, b)| a != b)
            .unwrap_or(encoded.len().min(bytes.len()));
        return Err(invalid(format!(
            "recipe round-trip differs at byte {offset}"
        )));
    }

    let wood = &groups[25];
    if wood.decraft_item_id.get() != 9
        || !wood
            .valid_items
            .iter()
            .map(|id| id.get())
            .eq([9, 619, 620, 621, 911, 1729, 2503, 2504, 5215])
    {
        return Err(invalid("unexpected Wood group (25)"));
    }

    let mut report = format!(
        "Terraria {VERSION} release {} TRREC1 groups={} recipes={}\n",
        book.release(),
        groups.len(),
        rows.len()
    );
    let mut check = |index: usize,
                     name: &str,
                     output: (u16, u16),
                     items: &[(u16, u16)],
                     station: Option<u16>,
                     accepted: &[i32],
                     flags: Flags|
     -> io::Result<()> {
        let row = &rows[index];
        if (row.create_item.get(), row.create_stack) != output
            || !row
                .ingredients
                .iter()
                .map(|s| (s.item_id.get(), s.count))
                .eq(items.iter().copied())
            || !row.required_tiles.iter().map(|id| id.get()).eq(station)
            || row.accepted_groups != accepted
            || row.flags != flags
        {
            return Err(invalid(format!(
                "unexpected {name} ({}) recipe {index}",
                output.0
            )));
        }
        report.push_str(&format!("{name} ({}) recipe {index} checked\n", output.0));
        Ok(())
    };
    check(
        0,
        "Torch from Gel + Wood",
        (8, 3),
        &[(23, 1), (9, 1)],
        None,
        &[25],
        Flags::default(),
    )?;
    check(
        1014,
        "Work Bench",
        (36, 1),
        &[(9, 10)],
        None,
        &[],
        Flags::default(),
    )?;
    for (index, sword, flag) in [(2903, 46, Flags::CORRUPTION), (2904, 795, Flags::CRIMSON)] {
        check(
            index,
            "Night's Edge",
            (273, 1),
            &[(sword, 1), (155, 1), (190, 1), (121, 1)],
            Some(26),
            &[],
            flag,
        )?;
    }
    check(
        2907,
        "Terra Blade",
        (757, 1),
        &[(675, 1), (674, 1), (1570, 1)],
        Some(134),
        &[],
        Flags::default(),
    )?;
    check(
        2908,
        "Zenith",
        (4956, 1),
        &[
            (757, 1),
            (3063, 1),
            (3065, 1),
            (2880, 1),
            (1826, 1),
            (3018, 1),
            (65, 1),
            (1123, 1),
            (989, 1),
            (3507, 1),
        ],
        Some(134),
        &[],
        Flags::default(),
    )?;
    check(
        266,
        "Silver Bullet",
        (278, 70),
        &[(97, 70), (21, 1)],
        Some(16),
        &[],
        Flags::default(),
    )?;
    let (recipe, results) = book
        .shimmer_decraft(rows[266].create_item)
        .ok_or_else(|| invalid("missing Silver Bullet decrafting recipe"))?;
    if recipe.id != 266
        || results != recipe.custom_shimmer_results
        || !results
            .iter()
            .map(|s| (s.item_id.get(), s.count))
            .eq([(97, 70), (14, 1)])
    {
        return Err(invalid("unexpected Silver Bullet custom shimmer results"));
    }
    report.push_str(&format!(
        "Custom shimmer results checked\nByte-for-byte identical round-trip ({} bytes)\n",
        bytes.len()
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_and_incomplete_recipe_books() {
        let mut empty = b"TRREC1\0\0".to_vec();
        empty.extend(CUR_RELEASE.to_le_bytes());
        empty.extend([0; 8]);
        assert!(
            verify_recipes(&empty)
                .unwrap_err()
                .to_string()
                .contains("3603")
        );
        empty[8] ^= 1;
        assert!(
            verify_recipes(&empty)
                .unwrap_err()
                .to_string()
                .contains("release")
        );
        assert_eq!(
            verify_recipes(b"bad").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn rejects_corrupt_and_sparse_inputs() {
        assert_eq!(
            verify_catalog(b"bad").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let sparse = GameCatalog::starter_vanilla().to_bytes();
        assert!(
            verify_catalog(&sparse)
                .unwrap_err()
                .to_string()
                .contains("tiles")
        );
    }

    #[test]
    fn full_counts_alone_do_not_pass_verification() {
        let mut c = GameCatalog::starter_vanilla();
        // Fill gaps with synthetic duplicates carrying distinct IDs.
        macro_rules! fill {
            ($table:ident, $count:expr, $id:ident) => {{
                let mut rows = vec![c.$table[0]; $count];
                for (index, row) in rows.iter_mut().enumerate() {
                    row.id = tr_core::$id::from_index(index).unwrap();
                }
                for row in &c.$table {
                    rows[row.id.index()] = *row;
                }
                c.$table = rows;
            }};
        }
        fill!(tiles, TILE_COUNT, TileId);
        fill!(walls, WALL_COUNT, WallId);
        fill!(items, ITEM_COUNT, ItemId);
        fill!(npcs, NPC_COUNT, NpcId);
        fill!(projectiles, PROJECTILE_COUNT, ProjId);
        fill!(buffs, BUFF_COUNT, BuffId);

        let err = verify_catalog(&c.to_bytes()).unwrap_err();
        assert!(err.to_string().contains("Copper Pickaxe"));
        c.items[3509].pick = 35;
        c.npcs[398].life_max = 50_000;
        let report = verify_catalog(&c.to_bytes()).unwrap();
        assert!(report.contains("Byte-for-byte identical"));
        c.items[4956].shoot = None;
        assert!(
            verify_catalog(&c.to_bytes())
                .unwrap_err()
                .to_string()
                .contains("Zenith")
        );
    }
}
