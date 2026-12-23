use super::*;

#[test]
fn known_cbc_bytes_and_padding() {
    // Independently generated with OpenSSL AES-128-CBC, including a
    // full padding block and the game's UTF-16LE key and IV.
    let expected = [
        0x1d, 0x63, 0x89, 0x09, 0xf8, 0xa5, 0xd0, 0x28, 0x01, 0x41, 0x7d, 0xdf, 0x21, 0x37, 0xb7,
        0xe2, 0x91, 0xda, 0x2a, 0x7a, 0x1d, 0x54, 0x5e, 0x03, 0x44, 0x01, 0x3b, 0x70, 0x11, 0x80,
        0x6e, 0x49,
    ];
    let plain = b"0123456789abcdef";
    assert_eq!(encrypt(plain), expected);
    assert_eq!(decrypt(&expected).unwrap(), plain);
    let mut bad = expected;
    bad[0] ^= 1;
    assert!(decrypt(&bad).is_err());
    for invalid_length in [0, 17, 255] {
        let mut bad = expected;
        bad[15] ^= 16 ^ invalid_length;
        assert!(decrypt(&bad).is_err());
    }
    assert!(decrypt(&[]).is_err());
    assert!(decrypt(&expected[..31]).is_err());
    for n in 0..33 {
        let input = vec![42; n];
        assert_eq!(decrypt(&encrypt(&input)).unwrap(), input);
    }
}

#[test]
fn encrypted_player_round_trip() {
    let mut player = PlayerFile {
        metadata: Metadata {
            revision: 13,
            favorite_flags: 0x8000_0000_0000_0001,
        },
        name: "Δ".repeat(65),
        difficulty: 2,
        play_time_ticks: 100_000_000_000,
        appearance: Appearance {
            hair_style: 117,
            hair_dye: 4,
            team: 2,
            hidden_accessories: 0x8101,
            hidden_equipment: 0x83,
            skin_variant: 5,
        },
        stats: Stats {
            life: 310,
            max_life: 400,
            mana: 42,
            max_mana: 200,
            artisan_loaf: true,
            extra_upgrade: true,
            pve_deaths: 16,
            ..Stats::default()
        },
        spawn_points: vec![
            SpawnPoint {
                x: 25,
                y: 87,
                world_id: 890,
                world_name: "Pond".into(),
            },
            SpawnPoint {
                x: 0,
                y: 12,
                world_id: -3,
                world_name: "泉".into(),
            },
        ],
        raw_tail: (0..=255).collect(),
        ..PlayerFile::default()
    };
    player.colors.eyes = [100, 77, 14];
    player.active_loadout.vanity[4] = EquippedItem {
        item_id: 88,
        prefix: 7,
        favorite: true,
    };
    player.inventory[57] = InventoryItem {
        item_id: 40,
        stack: 356,
        prefix: 0,
        favorite: true,
    };
    player.equipment[2].item.item_id = 75;
    player.equipment[2].dye.item_id = 1007;
    player.safe[39] = BankItem {
        item_id: 5,
        stack: 700,
        prefix: 3,
    };
    player.void_vault[0] = player.inventory[57];
    player.buffs[43] = Buff {
        id: 123,
        time: 654_321,
    };

    let bytes = player.encode().unwrap();
    assert_eq!(bytes.len() % 16, 0);
    let plain = decrypt(&bytes).unwrap();
    assert_eq!(plain, player.encode_plaintext().unwrap());
    assert_eq!(&plain[..12], b"\x49\x01\0\0relogic\x03");
    assert_eq!(&plain[24..26], &[0x82, 1]);
    let mut loaded = PlayerFile::decode(&bytes).unwrap();
    assert_eq!(loaded, player);
    assert_eq!(loaded.encode().unwrap(), bytes);
    assert!(loaded.metadata.is_favorite());
    loaded.metadata.set_favorite(false);
    assert_eq!(loaded.metadata.favorite_flags, 1 << 63);
    loaded.metadata.set_favorite(true);
    assert_eq!(loaded.metadata, player.metadata);
}

#[test]
fn fixed_offsets_and_isolated_stack_edit() {
    // Construct the plaintext independently of the serializer, with one
    // ASCII name byte and markers at the boundaries between slot formats.
    let mut bytes = vec![0; 2749];
    bytes[..12].copy_from_slice(b"\x49\x01\0\0relogic\x03");
    bytes[24..27].copy_from_slice(b"\x01Q\x03");
    bytes[35] = 91; // hair
    bytes[45..49].copy_from_slice(&400_i32.to_le_bytes());
    bytes[65] = 1; // release 324 flag
    bytes[103..106].copy_from_slice(&[7, 8, 9]);
    bytes[106..112].copy_from_slice(&[1, 1, 0, 0, 12, 1]);
    bytes[285] = 1; // last loadout dye favorite
    bytes[286..296].copy_from_slice(&[3, 0, 0, 0, 255, 1, 0, 0, 13, 1]);
    bytes[866..876].copy_from_slice(&[4, 0, 0, 0, 10, 5, 0, 0, 0, 11]);
    bytes[916] = 6;
    bytes[1276] = 7;
    bytes[1636] = 8;
    bytes[1996] = 9;
    bytes[2395] = 1;
    bytes[2396] = 0x81;
    bytes[2397] = 17;
    bytes[2745..2749].copy_from_slice(&300_i32.to_le_bytes());
    bytes.extend_from_slice(&(-1_i32).to_le_bytes());
    bytes.extend_from_slice(b"\x00\xfftail");

    let mut save = PlayerFile::decode_plaintext(&bytes).unwrap();
    assert_eq!(save.appearance.hair_style, 91);
    assert_eq!(save.stats.life, 400);
    assert!(save.stats.extra_upgrade);
    assert_eq!(save.colors.shoes, [7, 8, 9]);
    assert_eq!(save.active_loadout.worn[0].item_id, 257);
    assert!(save.active_loadout.dyes[9].favorite);
    assert_eq!(save.inventory[0].stack, 511);
    assert_eq!(save.equipment[0].dye.item_id, 5);
    assert_eq!(save.piggy_bank[0].item_id, 6);
    assert_eq!(save.safe[0].item_id, 7);
    assert_eq!(save.defenders_forge[0].item_id, 8);
    assert_eq!(save.void_vault[0].item_id, 9);
    assert!(save.void_vault[39].favorite);
    assert_eq!(save.void_vault_flags, 0x81);
    assert_eq!(save.buffs[0].id, 17);
    assert_eq!(save.buffs[43].time, 300);
    assert_eq!(save.raw_tail, b"\x00\xfftail");
    assert_eq!(save.encode_plaintext().unwrap(), bytes);
    save.inventory[0].stack = 9999;
    bytes[290..294].copy_from_slice(&9999_i32.to_le_bytes());
    assert_eq!(save.encode_plaintext().unwrap(), bytes);
}

#[test]
fn spawn_table_limits() {
    let mut save = PlayerFile {
        spawn_points: vec![SpawnPoint::default(); MAX_SPAWNS],
        raw_tail: vec![1, 2, 3, 4],
        ..PlayerFile::default()
    };
    let plain = save.encode_plaintext().unwrap();
    assert_eq!(PlayerFile::decode_plaintext(&plain).unwrap(), save);
    save.spawn_points.push(SpawnPoint::default());
    assert!(save.encode_plaintext().is_err());
    save.spawn_points.truncate(1);
    save.spawn_points[0].x = -1;
    assert!(save.encode_plaintext().is_err());
}

#[test]
fn rejects_malformed_header_boolean_and_truncation() {
    let save = PlayerFile {
        spawn_points: vec![SpawnPoint {
            world_name: "Moon".into(),
            ..SpawnPoint::default()
        }],
        ..PlayerFile::default()
    };
    let plain = save.encode_plaintext().unwrap();
    for (offset, value) in [(0, 0), (4, 0), (11, 2), (60, 2)] {
        let mut bad = plain.clone();
        bad[offset] = value;
        assert!(PlayerFile::decode_plaintext(&bad).is_err());
    }
    for end in [
        0,
        23,
        25,
        70,
        180,
        730,
        2300,
        2650,
        plain.len() - 5,
        plain.len() - 1,
    ] {
        assert!(
            PlayerFile::decode_plaintext(&plain[..end]).is_err(),
            "end {end}"
        );
    }
    let mut bad = plain;
    bad[24..29].fill(0xff);
    assert!(PlayerFile::decode(&encrypt(&bad)).is_err());
}
