//! Payload readers and writers keyed by [tr_core::MessageId] (1 through 166).

/// One complete packet with its length and message ID removed from the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub id: tr_core::MessageId,
    pub payload: &'a [u8],
}
