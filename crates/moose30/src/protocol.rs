//! MOOSE30 serial link framing. Must match the adapter firmware
//! (`firmware/main/protocol.h` and `frame_codec.c` in the MOOSE30 repository).
//!
//! Every frame: `0x7E`, then the escaped body
//! `type (1) | length (2, LE) | payload | CRC-16/CCITT-FALSE (2, LE)`.
//! `0x7E` and `0x7D` inside the body are sent as `0x7D, byte ^ 0x20`.

pub const PROTO_VERSION: u32 = 1;
pub const MAX_PAYLOAD: usize = 1600;

pub const START: u8 = 0x7E;
pub const ESC: u8 = 0x7D;
pub const ESC_XOR: u8 = 0x20;

pub const FRAME_NET: u8 = 0x01;
pub const FRAME_AUDIO: u8 = 0x02;
pub const FRAME_CTRL: u8 = 0x03;
pub const FRAME_HEARTBEAT: u8 = 0x04;

pub const CMD_HELLO: u8 = 0x01;
pub const CMD_IDENT: u8 = 0x02;
pub const CMD_LINK_STATE: u8 = 0x03;
pub const CMD_ECHO_REQ: u8 = 0x10;
pub const CMD_ECHO_REPLY: u8 = 0x11;
pub const CMD_STATS_REQ: u8 = 0x12;
pub const CMD_STATS_REPLY: u8 = 0x13;

/// CRC-16/CCITT-FALSE (poly 0x1021). Pass `0xFFFF` for a fresh CRC.
pub fn crc16(data: &[u8], mut crc: u16) -> u16 {
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc
}

fn push_escaped(out: &mut Vec<u8>, byte: u8) {
    if byte == START || byte == ESC {
        out.push(ESC);
        out.push(byte ^ ESC_XOR);
    } else {
        out.push(byte);
    }
}

/// Encodes one frame, or `None` if the payload is longer than [`MAX_PAYLOAD`].
pub fn encode_frame(frame_type: u8, payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    let length = u16::try_from(payload.len()).ok()?;
    let header = [frame_type, length.to_le_bytes()[0], length.to_le_bytes()[1]];
    let crc = crc16(payload, crc16(&header, 0xFFFF));
    let mut out = Vec::with_capacity(1 + 2 * (header.len() + payload.len() + 2));
    out.push(START);
    for &byte in header.iter().chain(payload).chain(&crc.to_le_bytes()) {
        push_escaped(&mut out, byte);
    }
    Some(out)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecoderStats {
    pub frames_ok: u64,
    pub crc_errors: u64,
    /// A start byte arrived in the middle of a frame.
    pub resyncs: u64,
    /// Length field above [`MAX_PAYLOAD`].
    pub too_long: u64,
}

/// Byte-stream decoder. Bytes between frames (for example the ESP32's boot
/// banner) are ignored, and a start byte always begins a new frame, so damage
/// costs at most the frame it hits.
#[derive(Debug)]
pub struct Decoder {
    in_frame: bool,
    escape: bool,
    body: Vec<u8>,
    need: usize,
    pub stats: DecoderStats,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            in_frame: false,
            escape: false,
            body: Vec::with_capacity(MAX_PAYLOAD + 5),
            need: 0,
            stats: DecoderStats::default(),
        }
    }

    /// Feeds raw bytes; `on_frame(type, payload)` runs once per valid frame.
    pub fn feed(&mut self, data: &[u8], mut on_frame: impl FnMut(u8, &[u8])) {
        for &raw in data {
            if raw == START {
                if self.in_frame && !self.body.is_empty() {
                    self.stats.resyncs += 1;
                }
                self.in_frame = true;
                self.escape = false;
                self.body.clear();
                self.need = 0;
                continue;
            }
            if !self.in_frame {
                continue;
            }
            if raw == ESC {
                self.escape = true;
                continue;
            }
            let byte = if self.escape {
                self.escape = false;
                raw ^ ESC_XOR
            } else {
                raw
            };
            self.body.push(byte);

            if self.body.len() == 3 {
                let length = usize::from(u16::from_le_bytes([self.body[1], self.body[2]]));
                if length > MAX_PAYLOAD {
                    self.stats.too_long += 1;
                    self.in_frame = false;
                    continue;
                }
                self.need = 3 + length + 2;
            }
            if self.need != 0 && self.body.len() == self.need {
                self.in_frame = false;
                let split = self.body.len() - 2;
                let want = crc16(&self.body[..split], 0xFFFF);
                let got = u16::from_le_bytes([self.body[split], self.body[split + 1]]);
                if want == got {
                    self.stats.frames_ok += 1;
                    on_frame(self.body[0], &self.body[3..split]);
                } else {
                    self.stats.crc_errors += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(bytes: &[u8]) -> (Vec<(u8, Vec<u8>)>, DecoderStats) {
        let mut decoder = Decoder::new();
        let mut frames = Vec::new();
        decoder.feed(bytes, |kind, payload| frames.push((kind, payload.to_vec())));
        (frames, decoder.stats)
    }

    #[test]
    fn crc_matches_the_ccitt_false_check_value() {
        assert_eq!(crc16(b"123456789", 0xFFFF), 0x29B1);
    }

    #[test]
    fn matches_the_firmware_byte_for_byte() {
        // Produced by the MOOSE30 firmware's m30_encode() for a HELLO and an
        // escape-heavy frame; any change here breaks the adapter.
        assert_eq!(
            encode_frame(FRAME_CTRL, &[CMD_HELLO]),
            Some(vec![0x7E, 0x03, 0x01, 0x00, 0x01, 0x0D, 0x38])
        );
        assert_eq!(
            encode_frame(FRAME_NET, &[0x7E, 0x7D, 0x00]),
            Some(vec![
                0x7E, 0x01, 0x03, 0x00, 0x7D, 0x5E, 0x7D, 0x5D, 0x00, 0x6E, 0x18
            ])
        );
    }

    #[test]
    fn round_trips_every_size_and_escape() {
        let mut stream = b"ets Jun  8 2016 boot noise\r\n".to_vec();
        let mut expected = Vec::new();
        for size in [0_usize, 1, 13, 600, MAX_PAYLOAD] {
            let payload: Vec<u8> = (0..size).map(|i| (i * 7 + 0x7D) as u8).collect();
            stream.extend(encode_frame(FRAME_NET, &payload).expect("fits"));
            expected.push((FRAME_NET, payload));
        }
        let (frames, stats) = decode_all(&stream);
        assert_eq!(frames, expected);
        assert_eq!(stats.crc_errors, 0);
    }

    #[test]
    fn rejects_corruption_and_recovers_on_the_next_frame() {
        let mut bad = encode_frame(FRAME_NET, b"corrupted").expect("fits");
        bad[6] ^= 1;
        let mut stream = bad;
        stream.extend_from_slice(&encode_frame(FRAME_NET, &[1; 50]).expect("fits")[..20]);
        stream.extend(encode_frame(FRAME_HEARTBEAT, &[]).expect("fits"));
        let (frames, stats) = decode_all(&stream);
        assert_eq!(frames, vec![(FRAME_HEARTBEAT, Vec::new())]);
        assert_eq!(stats.crc_errors, 1);
        assert_eq!(stats.resyncs, 1);
    }

    #[test]
    fn refuses_oversized_payloads() {
        assert!(encode_frame(FRAME_NET, &[0; MAX_PAYLOAD + 1]).is_none());
    }
}
