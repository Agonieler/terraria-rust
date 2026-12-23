use super::*;
use tr_core::{TileId, WallId};

fn entities() -> Vec<TileEntity> {
    use EntityData::*;
    let item = EntityItem {
        item_id: 400,
        prefix: 7,
        stack: 25,
    };
    let items = vec![
        item.clone(),
        EntityItem {
            item_id: 351,
            prefix: 3,
            stack: 2,
        },
    ];
    [
        TrainingDummy(-1),
        ItemFrame(item.clone()),
        LogicSensor { check: 2, on: true },
        DisplayDoll {
            equipment: 0x81,
            dyes: 4,
            pose: 3,
            extra: 0x85,
            items: vec![item.clone(); 5],
        },
        WeaponRack(item.clone()),
        HatRack { mask: 9, items },
        FoodPlatter(item.clone()),
        Pylon,
        DisplayJar(item),
        KiteAnchor(23),
        CritterAnchor(64),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, data)| TileEntity {
        id: i as i32 + 10,
        position: [1, i as i16 + 30],
        data,
    })
    .collect()
}

fn synthetic_world() -> World {
    use CreativePower::*;
    let mut frame_important = [false; TILE_COUNT];
    frame_important[300] = true;
    frame_important[TILE_COUNT - 1] = true;
    let decorated = TileRun {
        repeats: 2,
        ids: TileIds {
            tile: Some(TileId::new(300).unwrap()),
            wall: Some(WallId::new(301).unwrap()),
        },
        frame: Some([18, -2]),
        tile_paint: Some(9),
        wall_paint: Some(21),
        liquid: Some((Liquid::Shimmer, 175)),
        wires: [true; 4],
        shape: 2,
        actuator: true,
        inactive: true,
        invisible_tile: true,
        invisible_wall: true,
        fullbright_tile: true,
        fullbright_wall: true,
        ..TileRun::default()
    };
    let stone = TileRun {
        ids: TileIds {
            tile: Some(TileId::new(1).unwrap()),
            wall: None,
        },
        ..TileRun::default()
    };
    let mut column = vec![decorated];
    for (index, liquid) in [Liquid::Water, Liquid::Lava, Liquid::Honey]
        .into_iter()
        .enumerate()
    {
        column.push(TileRun {
            shape: 3 + index as u8,
            liquid: Some((liquid, 255)),
            wires: std::array::from_fn(|i| i == index),
            ..stone
        });
    }
    column.push(TileRun {
        repeats: 293,
        shape: 1,
        ..stone
    });
    let header = WorldHeader {
        name: "Test Δ".into(),
        seed: "42".into(),
        id: -78,
        width: 2,
        height: 300,
        guid: [0xa5; 16],
        created: i64::MIN + 77,
        moon_phase: 3,
        tree_x: [3, 7, 9],
        surface: 42.5,
        wind_speed: -0.25,
        finished_anglers: vec!["A".into()],
        kill_counts: vec![7, 10],
        claimable_banners: vec![2, 257],
        extra_spawns: vec![[1, 20]],
        additional_flags: [true, false, true],
        manifest: "{}".into(),
        ..WorldHeader::default()
    };
    World {
        metadata: Metadata {
            revision: 10,
            favorite_flags: 0x8001,
        },
        offsets: [0; SECTIONS.len()],
        frame_important,
        frame_padding: 0xa0,
        footer: Footer {
            valid: true,
            name: header.name.clone(),
            id: header.id,
        },
        header,
        columns: vec![
            column,
            vec![TileRun {
                repeats: 299,
                ..TileRun::default()
            }],
        ],
        chests: vec![Chest {
            x: 0,
            y: 8,
            name: "Box".into(),
            slots: vec![
                ChestSlot::default(),
                ChestSlot {
                    stack: 999,
                    item_id: 3001,
                    prefix: 6,
                },
            ],
        }],
        signs: vec![Sign {
            text: "木".repeat(44),
            x: 1,
            y: 10,
        }],
        npcs: Npcs {
            shimmered: vec![17, 22],
            town: vec![
                TownNpc {
                    id: 17,
                    name: "A".into(),
                    position: [12.25, 40.5],
                    home: [1, 28],
                    variation: Some(3),
                    reserved_flags: 0x80,
                    ..TownNpc::default()
                },
                TownNpc {
                    id: 22,
                    name: "B".into(),
                    homeless: true,
                    homeless_despawn: true,
                    ..TownNpc::default()
                },
            ],
            pillars: vec![Pillar {
                id: 517,
                position: [8.0, 120.25],
            }],
        },
        entities: entities(),
        plates: vec![[0, 14], [1, 15]],
        rooms: vec![Room {
            npc_id: 17,
            x: 1,
            y: 28,
        }],
        bestiary: Bestiary {
            kills: vec![KillCount {
                key: "Bug".into(),
                count: 124,
            }],
            seen: vec!["Bug".into(), "Bird".into()],
            chatted: vec!["Town".into()],
        },
        powers: vec![
            FreezeTime(true),
            TimeRate(0.25),
            FreezeRain(false),
            FreezeWind(true),
            Difficulty(0.75),
            StopBiomeSpread(false),
        ],
    }
}

#[test]
fn all_sections_round_trip() {
    let mut expected = synthetic_world();
    let bytes = expected.encode().unwrap();
    assert_eq!(&bytes[..12], b"\x49\x01\0\0relogic\x02");
    let actual = World::decode(&bytes).unwrap();
    assert_eq!(actual.encode().unwrap(), bytes);

    // Only offsets and the original tile header hints are derived on write.
    expected.offsets = actual.offsets;
    for (column, decoded) in expected.columns.iter_mut().zip(&actual.columns) {
        for (run, saved) in column.iter_mut().zip(decoded) {
            run.encoding = saved.encoding;
        }
    }
    assert_eq!(actual, expected);
    let tile_bytes = &bytes[actual.offsets[1]..actual.offsets[2]];
    assert_eq!(
        tile_bytes,
        &[
            0x6f, 0x2f, 0xff, 0x1e, // headers, all wires and coatings
            44, 1, 18, 0, 254, 255, 9, // tile, frame, paint
            45, 21, 175, 1, 2, // wall, paint, shimmer, high wall byte, short run
            0x0b, 0x32, 1, 255, // water
            0x13, 0x44, 1, 255, // lava
            0x1b, 0x58, 1, 255, // honey
            0x83, 0x10, 1, 37, 1, // half brick, 293 repeats
            0x80, 43, 1, // next column, 299 repeats
        ]
    );
}

#[test]
fn preserves_wide_headers_and_run_boundaries() {
    let mut world = synthetic_world();
    // Two identical empty runs with deliberately different storage widths.
    world.columns[1] = vec![
        TileRun {
            repeats: 149,
            encoding: [0xc1, 0x81, 1, 0x80],
            ..TileRun::default()
        },
        TileRun {
            repeats: 149,
            ..TileRun::default()
        },
    ];
    let bytes = world.encode().unwrap();
    let decoded = World::decode(&bytes).unwrap();
    assert_eq!(decoded.columns[1].len(), 2);
    assert_eq!(
        &bytes[decoded.offsets[2] - 8..decoded.offsets[2]],
        &[0xc1, 0x81, 1, 0x80, 149, 0, 0x40, 149]
    );
    assert_eq!(decoded.encode().unwrap(), bytes);
}

#[test]
fn changing_name_rebuilds_pointers_and_footer_only() {
    let bytes = synthetic_world().encode().unwrap();
    let mut world = World::decode(&bytes).unwrap();
    let before = world.offsets;
    world.header.name.push('!');
    let updated = world.encode().unwrap();
    let decoded = World::decode(&updated).unwrap();
    assert_eq!(decoded.footer.name, world.header.name);
    assert_eq!(decoded.offsets[0], before[0]);
    for (new, old) in decoded.offsets[1..].iter().zip(&before[1..]) {
        assert_eq!(*new, old + 1);
    }
    assert_eq!(
        &bytes[before[1]..before[10]],
        &updated[decoded.offsets[1]..decoded.offsets[10]]
    );
    assert_eq!(decoded.encode().unwrap(), updated);
}

#[test]
fn rejects_corrupt_sections_and_truncations() {
    let bytes = synthetic_world().encode().unwrap();
    let offsets = World::decode(&bytes).unwrap().offsets;
    for end in offsets.into_iter().chain([0, 24, bytes.len() - 1]) {
        assert!(World::decode(&bytes[..end]).is_err(), "end {end}");
    }
    for (offset, value) in [
        (0, 328),
        (26, -1),
        (30, offsets[0] as i32),
        (34, i32::MAX),
        (offsets[5], i32::MAX),
        (offsets[6], -1),
        (bytes.len() - 4, 0),
    ] {
        let mut bad = bytes.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(World::decode(&bad).is_err(), "offset {offset}");
    }
    let mut bad = bytes.clone();
    bad[offsets[2] - 2..offsets[2]].copy_from_slice(&300_u16.to_le_bytes());
    assert!(
        World::decode(&bad)
            .unwrap_err()
            .to_string()
            .contains("crosses column")
    );
    let mut bad = bytes;
    bad[offsets[5] + 4] = 255;
    assert!(World::decode(&bad).is_err());
}

#[test]
fn rejects_inconsistent_records_before_writing() {
    let mut world = synthetic_world();
    world.columns[0][0].frame = None;
    assert!(world.encode().is_err());
    let mut world = synthetic_world();
    world.columns[1][0].repeats = 298;
    assert!(world.encode().is_err());
    world.columns[1][0].repeats = 300;
    assert!(world.encode().is_err());
    let mut world = synthetic_world();
    world.entities[0].data = EntityData::HatRack {
        mask: 1,
        items: vec![],
    };
    assert!(world.encode().is_err());
}
