//! Opt-in TCP comparison against the release 329 small-world fixture.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tr_core::{IVec2, MESSAGE_COUNT, VERSION};
use tr_protocol::frame::{decode_frame, encode_frame};
pub use tr_protocol::packet::Packet;
use tr_protocol::packet::{CONNECT_VERSION, PacketMessage as Message};

const TIMEOUT: Duration = Duration::from_secs(15);

// Stable fields from the small world with seed 12345. Time and weather vary.
const WORLD_NAME: &str = "VanillaTest";
const WORLD_ID: i32 = 1_904_902_962;
const SIZE: (i16, i16) = (4200, 1200);
const SPAWN: (i16, i16) = (2095, 232);

/// Run the fixture handshake through receipt of message 49, without entering play.
pub fn probe(endpoint: &str) -> io::Result<()> {
    let mut error = io::Error::other("no server address resolved");
    for addr in endpoint.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, TIMEOUT) {
            Ok(mut stream) => {
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                stream.set_nodelay(true)?;
                println!("Terraria {VERSION} protocol probe at {addr}");
                return exchange(&mut stream, &mut io::stdout().lock());
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

fn send(stream: &mut impl Write, message: Message) -> io::Result<()> {
    let mut bytes = Vec::new();
    let payload = message.encode().map_err(io::Error::other)?;
    encode_frame(message.id(), &payload, &mut bytes).map_err(io::Error::other)?;
    stream.write_all(&bytes)
}

fn send_character(stream: &mut impl Write, player_id: u8) -> io::Result<()> {
    for message in [
        Message::PlayerInfo {
            player_id,
            skin_variant: 0,
            hair: 1,
            voice_variant: 0,
            voice_pitch: 0.0,
            name: "ProtocolProbe".into(),
            hair_dye: 0,
            visibility: [0; 3],
            colors: [[120, 100, 90]; 7],
            flags: [0; 3],
        },
        Message::PlayerLife {
            player_id,
            life: 100,
            max_life: 100,
            trailing: vec![],
        },
        Message::PlayerMana {
            player_id,
            mana: 20,
            max_mana: 20,
            trailing: vec![],
        },
        Message::InventorySlot {
            player_id,
            slot: 0,
            stack: 0,
            prefix: 0,
            item_type: 0,
            flags: 0,
        },
        Message::RequestWorldData,
    ] {
        send(stream, message)?;
    }
    Ok(())
}

fn receive(stream: &mut impl Read, frame: &mut Vec<u8>) -> io::Result<Message> {
    frame.resize(2, 0);
    stream.read_exact(frame)?;
    let len = usize::from(u16::from_le_bytes([frame[0], frame[1]]));
    frame.resize(len.max(2), 0);
    stream.read_exact(&mut frame[2..])?;
    let (packet, _) = decode_frame(frame)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("incomplete frame"))?;
    let id = packet.id.get();
    let message = Message::decode(packet)
        .map_err(|e| io::Error::other(format!("ID {id} ({} bytes): {e}", packet.payload.len())))?;
    let encoded = message.encode().map_err(io::Error::other)?;
    if encoded != packet.payload {
        let offset = encoded
            .iter()
            .zip(packet.payload)
            .position(|(a, b)| a != b)
            .unwrap_or(encoded.len().min(packet.payload.len()));
        return Err(io::Error::other(format!(
            "ID {id} re-encoding differs at payload offset {offset}"
        )));
    }
    Ok(message)
}

#[derive(Default)]
struct Transfer {
    slot: Option<u8>,
    requested_tiles: bool,
    expected: Option<i32>,
    sections: Vec<tr_core::Rect>,
}

impl Transfer {
    fn accept(
        &mut self,
        msg: Message,
        stream: &mut impl Write,
        log: &mut impl Write,
    ) -> io::Result<bool> {
        match msg {
            Message::Disconnect { reason } => {
                writeln!(log, "Disconnect {reason:?}")?;
                return Err(io::Error::other(format!("server disconnected: {reason:?}")));
            }
            Message::SetUserSlot { player_id, flags } => {
                writeln!(log, "SetUserSlot player_id={player_id} flags={flags:#04x}")?;
                if self.slot.replace(player_id).is_some() || player_id == u8::MAX {
                    return Err(io::Error::other("duplicate or invalid player slot"));
                }
                send_character(stream, player_id)?;
                writeln!(
                    log,
                    "TX 4 PlayerInfo, 16 PlayerLife, 42 PlayerMana, 5 InventorySlot, 6 RequestWorldData"
                )?;
            }
            Message::WorldInfo {
                world_name,
                width,
                height,
                world_id,
                spawn_x,
                spawn_y,
                game_mode,
                time,
                time_flags,
                moon_phase,
                world_surface,
                rock_layer,
                ..
            } => {
                writeln!(
                    log,
                    "WorldInfo {world_name:?} {width}x{height} world_id={world_id} spawn=({spawn_x},{spawn_y}) mode={game_mode} time={time} flags={time_flags:#04x} moon={moon_phase} surface={world_surface} rock={rock_layer}"
                )?;
                if self.slot.is_none() {
                    return Err(io::Error::other("WorldInfo before SetUserSlot"));
                }
                if world_name != WORLD_NAME
                    || (width, height) != SIZE
                    || world_id != WORLD_ID
                    || (spawn_x, spawn_y) != SPAWN
                {
                    return Err(io::Error::other(format!(
                        "expected {WORLD_NAME:?} {SIZE:?} world_id={WORLD_ID} spawn={SPAWN:?}"
                    )));
                }
                if !self.requested_tiles {
                    send(stream, Message::RequestTileData { x: -1, y: -1 })?;
                    writeln!(log, "TX 8 RequestTileData (-1,-1)")?;
                    self.requested_tiles = true;
                }
            }
            Message::Status {
                status_max,
                text,
                flags,
            } => {
                writeln!(log, "Status max={status_max} {text:?} flags={flags:#04x}")?;
                if !self.requested_tiles || status_max <= 0 {
                    return Err(io::Error::other("unexpected section status"));
                }
                self.expected = Some(status_max);
            }
            Message::TileSection(section) => {
                let r = section.bounds();
                writeln!(
                    log,
                    "TileSection #{} ({},{}) {}x{} compressed={} B",
                    self.sections.len() + 1,
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    section.compressed().len()
                )?;
                if self.expected.is_none()
                    || r.right() > i64::from(SIZE.0)
                    || r.bottom() > i64::from(SIZE.1)
                    || self.sections.contains(&r)
                {
                    return Err(io::Error::other(
                        "unexpected, duplicate or out-of-world section",
                    ));
                }
                self.sections.push(r);
            }
            Message::SectionTileFrame {
                start_x,
                start_y,
                end_x,
                end_y,
            } => {
                writeln!(
                    log,
                    "SectionTileFrame ({start_x},{start_y})..({end_x},{end_y})"
                )?;
            }
            Message::CompleteConnectionAndSpawn => {
                writeln!(log, "CompleteConnectionAndSpawn")?;
                let spawn = IVec2::new(SPAWN.0.into(), SPAWN.1.into());
                if self.expected != Some(self.sections.len() as i32)
                    || !self.sections.iter().any(|r| r.contains(spawn))
                {
                    return Err(io::Error::other(format!(
                        "incomplete spawn transfer, received {} sections, expected {:?}",
                        self.sections.len(),
                        self.expected
                    )));
                }
                return Ok(true);
            }
            Message::NetModule { module_id, data } => {
                writeln!(log, "NetModule module={module_id} ({} B)", data.len())?
            }
            other => writeln!(log, "{other:?}")?,
        }
        Ok(false)
    }
}

fn exchange(stream: &mut (impl Read + Write), log: &mut impl Write) -> io::Result<()> {
    send(
        stream,
        Message::ConnectRequest {
            version: CONNECT_VERSION.into(),
        },
    )?;
    writeln!(log, "TX 1 ConnectRequest {CONNECT_VERSION}")?;
    let mut transfer = Transfer::default();
    let mut counts = [0usize; MESSAGE_COUNT + 1];
    let mut frame = Vec::new();
    // Collapse only consecutive opaque packets (hundreds of chest slots).
    let mut raw_run = None;
    let mut opaque = 0;
    for n in 1..=10_000 {
        let msg = receive(stream, &mut frame)
            .map_err(|e| io::Error::other(format!("RX #{n} before completion: {e}")))?;
        let id = msg.id().get();
        counts[usize::from(id)] += 1;
        if let Some((first, previous)) = raw_run {
            if previous != id {
                writeln!(log, "RX #{first} ID {previous} raw x{}", n - first)?;
                raw_run = None;
            }
        }
        if matches!(msg, Message::Raw { .. }) {
            opaque += 1;
            raw_run.get_or_insert((n, id));
            continue;
        }
        write!(log, "RX #{n} ID {id} ")?;
        if transfer.accept(msg, stream, log)? {
            write!(
                log,
                "Received {n} packets ({} typed, {opaque} raw), counts",
                n - opaque
            )?;
            for (id, count) in counts.iter().enumerate() {
                if *count > 0 {
                    write!(log, " {id}={count}")?;
                }
            }
            writeln!(
                log,
                "\nTileSection={} SectionTileFrame={} CompleteConnectionAndSpawn=yes decode_errors=0",
                counts[10], counts[11]
            )?;
            return Ok(());
        }
    }
    Err(io::Error::other(
        "packet limit reached before CompleteConnectionAndSpawn",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::MessageId;
    use tr_protocol::packet::TileSection;

    #[derive(Default)]
    struct Replay {
        replies: io::Cursor<Vec<u8>>,
        requests: Vec<u8>,
    }

    impl Read for Replay {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            // Force read_exact to assemble even the two-byte frame length.
            let n = buf.len().min(1);
            self.replies.read(&mut buf[..n])
        }
    }

    impl Write for Replay {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.requests.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Replay {
        fn reply(&mut self, msg: Message) {
            send(self.replies.get_mut(), msg).unwrap();
        }
    }

    fn world(world_id: i32) -> Message {
        Message::WorldInfo {
            time: 123,
            time_flags: 2,
            moon_phase: 3,
            width: SIZE.0,
            height: SIZE.1,
            spawn_x: SPAWN.0,
            spawn_y: SPAWN.1,
            world_surface: 321,
            rock_layer: 432,
            world_id,
            world_name: WORLD_NAME.into(),
            game_mode: 0,
            trailing: vec![5, 6],
        }
    }

    #[test]
    fn fragmented_replay_uses_assigned_slot_and_requests_tiles_once() {
        let mut replay = Replay::default();
        replay.reply(Message::Raw {
            id: MessageId::new(163).unwrap(),
            payload: vec![1, 2, 3],
        });
        replay.reply(Message::SetUserSlot {
            player_id: 7,
            flags: 1,
        });
        replay.reply(world(WORLD_ID));
        replay.reply(world(WORLD_ID));
        replay.reply(Message::Status {
            status_max: 1,
            text: "Starting".into(),
            flags: 0,
        });
        // Stored DEFLATE block containing a synthetic rectangle around spawn.
        let section = TileSection::decode(&[
            1, 13, 0, 242, 255, 208, 7, 0, 0, 150, 0, 0, 0, 200, 0, 150, 0, 0,
        ])
        .unwrap();
        replay.reply(Message::TileSection(section));
        replay.reply(Message::SectionTileFrame {
            start_x: 10,
            start_y: 1,
            end_x: 10,
            end_y: 1,
        });
        replay.reply(Message::CompleteConnectionAndSpawn);
        let mut log = Vec::new();
        exchange(&mut replay, &mut log).unwrap();
        let log = String::from_utf8(log).unwrap();
        assert!(log.contains("7=2 9=1 10=1 11=1 49=1"));
        assert!(log.contains("CompleteConnectionAndSpawn=yes"));
        let mut requests = replay.requests.as_slice();
        for id in [1, 4, 16, 42, 5, 6, 8] {
            let (packet, len) = decode_frame(requests).unwrap().unwrap();
            assert_eq!(packet.id.get(), id);
            match id {
                1 => assert_eq!(packet.payload, b"\x0bTerraria329"),
                6 => assert!(packet.payload.is_empty()),
                8 => assert_eq!(packet.payload, [255; 8]),
                _ => assert_eq!(packet.payload[0], 7),
            }
            requests = &requests[len..];
        }
        assert!(requests.is_empty());
    }

    #[test]
    fn rejects_wrong_world_disconnect_and_incomplete_transfer() {
        for (msg, expected) in [
            (world(123), "expected"),
            (
                Message::Disconnect {
                    reason: "denied".into(),
                },
                "denied",
            ),
            (Message::CompleteConnectionAndSpawn, "incomplete spawn"),
        ] {
            let mut replay = Replay::default();
            replay.reply(Message::SetUserSlot {
                player_id: 2,
                flags: 0,
            });
            replay.reply(msg);
            let err = exchange(&mut replay, &mut Vec::new()).unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
    }

    #[test]
    fn reports_decode_errors_with_packet_number_and_id() {
        let mut replay = Replay::default();
        replay.replies.get_mut().extend([4, 0, 3, 5]);
        let err = exchange(&mut replay, &mut Vec::new())
            .unwrap_err()
            .to_string();
        assert!(err.contains("RX #1") && err.contains("ID 3"));
    }
}
