use tr_core::*;

#[test]
fn release_is_exact() {
    assert_eq!(VERSION, "1.4.6.2");
    assert_eq!(CUR_RELEASE, 329);
    assert_eq!(check_release(329), Ok(()));
    for other in [i32::MIN, -1, 0, 328, 330, i32::MAX] {
        assert_eq!(check_release(other), Err(UnsupportedRelease(other)));
    }
    assert_eq!(
        UnsupportedRelease(328).to_string(),
        "unsupported release 328, expected 329"
    );
}

// The expected endpoints are independent of the implementation's count table.
macro_rules! test_catalog {
    ($test:ident, $id:ident, $raw:ty, $count:ident, $first:literal..=$last:literal) => {
        #[test]
        fn $test() {
            let range = $first..=$last;
            assert_eq!($count, range.clone().count());
            assert_eq!($id::MIN.get(), $first);
            assert_eq!($id::MAX.get(), $last);
            assert_eq!(size_of::<$id>(), size_of::<$raw>());
            for raw in 0..=<$raw>::MAX {
                let result = $id::try_from(raw);
                if range.contains(&raw) {
                    let id = result.unwrap();
                    assert_eq!(<$raw>::from(id), raw);
                    assert_eq!(id.index(), usize::from(raw - $first));
                    assert_eq!($id::from_index(id.index()), Some(id));
                } else {
                    assert_eq!(
                        result,
                        Err(IdError {
                            kind: stringify!($id),
                            value: raw as u16,
                            min: $first,
                            max: $last,
                        })
                    );
                }
            }
            assert_eq!($id::from_index($count), None);
            assert_eq!($id::from_index(usize::MAX), None);
        }
    };
}

test_catalog!(tiles, TileId, u16, TILE_COUNT, 0..=753);
test_catalog!(walls, WallId, u16, WALL_COUNT, 0..=366);
test_catalog!(items, ItemId, u16, ITEM_COUNT, 0..=6195);
test_catalog!(npcs, NpcId, u16, NPC_COUNT, 0..=696);
test_catalog!(projectiles, ProjId, u16, PROJECTILE_COUNT, 0..=1136);
test_catalog!(buffs, BuffId, u16, BUFF_COUNT, 0..=400);
test_catalog!(prefixes, PrefixId, u8, PREFIX_COUNT, 0..=97);
test_catalog!(dusts, DustId, u16, DUST_COUNT, 0..=331);
test_catalog!(mounts, MountId, u8, MOUNT_COUNT, 0..=65);
test_catalog!(messages, MessageId, u8, MESSAGE_COUNT, 1..=166);

#[test]
fn message_error_includes_the_wire_range() {
    let error = MessageId::new(0).unwrap_err();
    assert_eq!(error.to_string(), "MessageId 0 is outside 1..=166");
}
