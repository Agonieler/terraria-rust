//! Bounded, distinct identifier domains. Only messages start at one.
//!
//! ```
//! use tr_core::{MessageId, MESSAGE_COUNT};
//!
//! let last = MessageId::try_from(166).unwrap();
//! assert_eq!(last.get(), 166);
//! assert_eq!(last.index(), MESSAGE_COUNT - 1);
//! assert!(MessageId::new(0).is_err());
//! ```
//!
//! ```compile_fail
//! use tr_core::{TileId, WallId};
//! let tile: TileId = WallId::new(1).unwrap();
//! ```

use crate::{IdError, constants::*};

macro_rules! define_id {
    ($name:ident, $raw:ty, $first:literal, $count:ident) => {
        const _: () = {
            let last = $count - 1 + $first;
            assert!($count > 0 && last <= <$raw>::MAX as usize);
        };

        #[doc = concat!("A validated identifier with `", stringify!($count), "` possible values.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(transparent)]
        pub struct $name($raw);

        impl $name {
            /// First valid ID.
            pub const MIN: Self = Self($first);
            /// Last valid ID.
            pub const MAX: Self = Self(($count - 1 + $first) as $raw);

            /// Check a raw ID before allowing it to index a catalog.
            pub const fn new(value: $raw) -> Result<Self, IdError> {
                if value >= Self::MIN.0 && value <= Self::MAX.0 {
                    Ok(Self(value))
                } else {
                    Err(IdError {
                        kind: stringify!($name),
                        value: value as u16,
                        min: Self::MIN.0 as u16,
                        max: Self::MAX.0 as u16,
                    })
                }
            }

            /// Return the original numeric ID.
            pub const fn get(self) -> $raw {
                self.0
            }

            /// Return the zero-based offset into a dense catalog.
            pub const fn index(self) -> usize {
                (self.0 - Self::MIN.0) as usize
            }

            /// Recover an ID from a zero-based catalog offset.
            pub const fn from_index(index: usize) -> Option<Self> {
                if index < $count {
                    Some(Self(index as $raw + Self::MIN.0))
                } else {
                    None
                }
            }
        }

        impl TryFrom<$raw> for $name {
            type Error = IdError;

            fn try_from(value: $raw) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for $raw {
            fn from(id: $name) -> Self {
                id.get()
            }
        }
    };
}

define_id!(TileId, u16, 0, TILE_COUNT);
define_id!(WallId, u16, 0, WALL_COUNT);
define_id!(ItemId, u16, 0, ITEM_COUNT);
define_id!(NpcId, u16, 0, NPC_COUNT);
define_id!(ProjId, u16, 0, PROJECTILE_COUNT);
define_id!(BuffId, u16, 0, BUFF_COUNT);
define_id!(PrefixId, u8, 0, PREFIX_COUNT);
define_id!(DustId, u16, 0, DUST_COUNT);
define_id!(MountId, u8, 0, MOUNT_COUNT);
define_id!(MessageId, u8, 1, MESSAGE_COUNT);
