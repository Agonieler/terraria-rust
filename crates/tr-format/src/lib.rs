//! Release 329 save codecs. The modules reserve space for lossless records and
//! binary readers and writers. Preserve opaque fields and original ordering
//! for unchanged files. The application owns conversion into simulation state.

pub mod player;
pub mod world;
