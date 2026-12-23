//! Incremental TCP frame boundaries, length validation, and frame encoding.
//!
//! A frame is a two-byte little-endian total length (including those two
//! bytes), one message ID byte, and the remaining payload bytes. The minimum
//! total length is therefore three.

use std::error::Error;
use std::fmt;

use tr_core::MessageId;

use crate::packet::Packet;

/// Smallest possible frame length: two length bytes plus one message ID byte.
pub const MIN_FRAME_LEN: usize = 3;
/// Largest frame length representable by the two-byte length field.
pub const MAX_FRAME_LEN: usize = u16::MAX as usize;
/// Largest payload that fits in a single frame.
pub const MAX_PAYLOAD_LEN: usize = MAX_FRAME_LEN - MIN_FRAME_LEN;

/// A malformed frame header or an unencodable payload length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The length field is smaller than the three-byte minimum.
    LengthTooShort(u16),
    /// The payload does not fit in the two-byte total length field.
    PayloadTooLarge(usize),
    /// The message ID byte is not in the valid range of 1 through 166.
    UnknownMessageId(u8),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthTooShort(length) => {
                write!(f, "frame length {length} is below minimum {MIN_FRAME_LEN}")
            }
            Self::PayloadTooLarge(length) => write!(
                f,
                "payload length {length} exceeds maximum {MAX_PAYLOAD_LEN}"
            ),
            Self::UnknownMessageId(id) => write!(f, "unknown message ID {id}"),
        }
    }
}

impl Error for FrameError {}

/// Decode one complete frame from the front of `buf`.
///
/// Returns `Ok(None)` when fewer bytes than the announced frame length are
/// available. On success, returns the borrowed packet and the number of bytes
/// consumed so a caller can process concatenated frames in a loop.
pub fn decode_frame(buf: &[u8]) -> Result<Option<(Packet<'_>, usize)>, FrameError> {
    if buf.len() < 2 {
        return Ok(None);
    }

    let total_len = u16::from_le_bytes([buf[0], buf[1]]);
    if total_len < MIN_FRAME_LEN as u16 {
        return Err(FrameError::LengthTooShort(total_len));
    }
    let total_len = usize::from(total_len);

    if buf.len() < 3 {
        return Ok(None);
    }
    let raw_id = buf[2];
    let id = MessageId::new(raw_id).map_err(|_| FrameError::UnknownMessageId(raw_id))?;

    if buf.len() < total_len {
        return Ok(None);
    }

    let payload = &buf[MIN_FRAME_LEN..total_len];
    Ok(Some((Packet { id, payload }, total_len)))
}

/// Append one framed packet to `out`.
///
/// The output is validated before anything is appended, so an error leaves
/// `out` unchanged.
pub fn encode_frame(id: MessageId, payload: &[u8], out: &mut Vec<u8>) -> Result<(), FrameError> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(FrameError::PayloadTooLarge(payload.len()));
    }

    let total_len = u16::try_from(payload.len() + MIN_FRAME_LEN)
        .map_err(|_| FrameError::PayloadTooLarge(payload.len()))?;
    out.extend_from_slice(&total_len.to_le_bytes());
    out.push(id.get());
    out.extend_from_slice(payload);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{MESSAGE_COUNT, MessageId};

    fn id(raw: u8) -> MessageId {
        MessageId::new(raw).expect("test message ID is valid")
    }

    #[test]
    fn encodes_and_decodes_simple_frame() {
        let mut bytes = Vec::new();
        encode_frame(id(1), b"hello", &mut bytes).unwrap();
        assert_eq!(bytes, [8, 0, 1, b'h', b'e', b'l', b'l', b'o']);

        let (packet, consumed) = decode_frame(&bytes).unwrap().unwrap();
        assert_eq!(packet.id, id(1));
        assert_eq!(packet.payload, b"hello");
        assert_eq!(consumed, bytes.len());
    }

    #[test]
    fn encodes_and_decodes_minimum_frame() {
        let mut bytes = Vec::new();
        encode_frame(id(166), b"", &mut bytes).unwrap();
        assert_eq!(bytes, [3, 0, 166]);

        let (packet, consumed) = decode_frame(&bytes).unwrap().unwrap();
        assert_eq!(packet.id, id(166));
        assert!(packet.payload.is_empty());
        assert_eq!(consumed, 3);
    }

    #[test]
    fn decodes_every_message_id_at_frame_boundary() {
        for raw in 1..=MESSAGE_COUNT as u8 {
            let mut bytes = Vec::new();
            encode_frame(id(raw), &[raw, raw.wrapping_add(1)], &mut bytes).unwrap();
            let (packet, consumed) = decode_frame(&bytes).unwrap().unwrap();
            assert_eq!(packet.id.get(), raw);
            assert_eq!(packet.payload, [raw, raw.wrapping_add(1)]);
            assert_eq!(consumed, bytes.len());
        }
    }

    #[test]
    fn partial_frames_return_none_at_every_boundary() {
        let mut bytes = Vec::new();
        encode_frame(id(42), b"abcdef", &mut bytes).unwrap();

        for split in 0..bytes.len() {
            assert!(
                decode_frame(&bytes[..split]).unwrap().is_none(),
                "split {split} should be incomplete"
            );
        }

        let (packet, consumed) = decode_frame(&bytes).unwrap().unwrap();
        assert_eq!(packet.id, id(42));
        assert_eq!(packet.payload, b"abcdef");
        assert_eq!(consumed, bytes.len());
    }

    #[test]
    fn decodes_concatenated_frames_and_leaves_partial_tail() {
        let payloads: [&[u8]; 4] = [b"", b"one", b"second frame", &[0xff; 300]];
        let ids = [1, 15, 82, 166];
        let mut stream = Vec::new();
        for (raw_id, payload) in ids.into_iter().zip(payloads) {
            encode_frame(id(raw_id), payload, &mut stream).unwrap();
        }
        let tail_start = stream.len();
        encode_frame(id(7), b"tail", &mut stream).unwrap();
        let partial = &stream[..stream.len() - 1];

        let mut offset = 0usize;
        let mut decoded = Vec::new();
        while let Some((packet, consumed)) = decode_frame(&partial[offset..]).unwrap() {
            decoded.push((packet.id.get(), packet.payload.to_vec()));
            offset += consumed;
        }

        assert_eq!(offset, tail_start);
        assert_eq!(
            decoded,
            vec![
                (1, b"".to_vec()),
                (15, b"one".to_vec()),
                (82, b"second frame".to_vec()),
                (166, vec![0xff; 300]),
            ]
        );
    }

    #[test]
    fn rejects_short_lengths_even_before_body_arrives() {
        for length in [0u16, 1, 2] {
            let header = length.to_le_bytes();
            assert_eq!(
                decode_frame(&header),
                Err(FrameError::LengthTooShort(length))
            );
            assert_eq!(
                decode_frame(&[header[0], header[1], 1, 2, 3]),
                Err(FrameError::LengthTooShort(length))
            );
        }
    }

    #[test]
    fn rejects_unknown_message_ids() {
        assert_eq!(
            decode_frame(&[3, 0, 0]),
            Err(FrameError::UnknownMessageId(0))
        );
        assert_eq!(
            decode_frame(&[3, 0, 167]),
            Err(FrameError::UnknownMessageId(167))
        );
        assert_eq!(
            decode_frame(&[3, 0, 255]),
            Err(FrameError::UnknownMessageId(255))
        );
    }

    #[test]
    fn rejects_oversized_payload_without_modifying_output() {
        let mut out = vec![0xaa, 0xbb];
        let payload = vec![0u8; MAX_PAYLOAD_LEN + 1];
        assert_eq!(
            encode_frame(id(1), &payload, &mut out),
            Err(FrameError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1))
        );
        assert_eq!(out, [0xaa, 0xbb]);
    }

    #[test]
    fn encodes_maximum_payload() {
        let payload = vec![0x5a; MAX_PAYLOAD_LEN];
        let mut bytes = Vec::new();
        encode_frame(id(1), &payload, &mut bytes).unwrap();
        assert_eq!(bytes.len(), MAX_FRAME_LEN);
        assert_eq!(&bytes[..2], &u16::MAX.to_le_bytes());

        let (packet, consumed) = decode_frame(&bytes).unwrap().unwrap();
        assert_eq!(packet.id, id(1));
        assert_eq!(packet.payload, payload);
        assert_eq!(consumed, MAX_FRAME_LEN);
    }

    #[test]
    fn appends_to_existing_output() {
        let mut out = vec![1, 2, 3];
        encode_frame(id(2), b"x", &mut out).unwrap();
        assert_eq!(out, [1, 2, 3, 4, 0, 2, b'x']);
    }

    #[test]
    fn error_display_is_informative() {
        assert!(
            FrameError::LengthTooShort(2)
                .to_string()
                .contains("below minimum")
        );
        assert!(
            FrameError::PayloadTooLarge(70000)
                .to_string()
                .contains("exceeds maximum")
        );
        assert!(
            FrameError::UnknownMessageId(200)
                .to_string()
                .contains("200")
        );
    }
}
