//! TCP packet codecs for release 329. The caller owns sockets and buffering.
//! Framing and message dispatch are separate so each can be tested on byte slices.

pub mod frame;
pub mod multiplayer_sync;
pub mod packet;
