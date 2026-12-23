//! Release identifiers and catalog lengths. Counts are suitable for array sizes.

use crate::UnsupportedRelease;

/// Desktop version string.
pub const VERSION: &str = "1.4.6.2";
/// Signed 32-bit file release number (`curRelease`).
pub const CUR_RELEASE: i32 = 329;

/// Number of tile IDs.
pub const TILE_COUNT: usize = 754;
/// Number of wall IDs.
pub const WALL_COUNT: usize = 367;
/// Number of item IDs.
pub const ITEM_COUNT: usize = 6196;
/// Number of NPC IDs.
pub const NPC_COUNT: usize = 697;
/// Number of projectile IDs.
pub const PROJECTILE_COUNT: usize = 1137;
/// Number of buff IDs.
pub const BUFF_COUNT: usize = 401;
/// Number of prefix IDs.
pub const PREFIX_COUNT: usize = 98;
/// Number of dust IDs.
pub const DUST_COUNT: usize = 332;
/// Number of mount IDs.
pub const MOUNT_COUNT: usize = 66;
/// Number of message IDs, numbered from 1 through 166 inclusive.
pub const MESSAGE_COUNT: usize = 166;

/// Validate a release field before interpreting release-specific data.
pub const fn check_release(actual: i32) -> Result<(), UnsupportedRelease> {
    if actual == CUR_RELEASE {
        Ok(())
    } else {
        Err(UnsupportedRelease(actual))
    }
}
