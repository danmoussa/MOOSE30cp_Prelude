//! IMA-ADPCM audio chunks for the MOOSE30 aux output. The decoder in the
//! adapter firmware (`adpcm.c`) must produce exactly what [`decode_sample`] does.
//!
//! Chunk payload: codec (1) | rate (1) | left predictor (2, LE, signed) |
//! left index (1) | right predictor (2, LE, signed) | right index (1) |
//! one byte per stereo frame (low nibble left, high nibble right).
//! The header holds the encoder state before the chunk, so every chunk decodes
//! on its own.

pub const CODEC_IMA_STEREO: u8 = 1;
pub const RATE_48000: u8 = 0;
pub const RATE_44100: u8 = 1;
pub const HEADER_LEN: usize = 8;

const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const INDEX_TABLE: [i8; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AdpcmState {
    pub predictor: i16,
    pub index: u8,
}

fn advance(state: &mut AdpcmState, nibble: u8) -> i16 {
    let step = STEP_TABLE[usize::from(state.index)];
    let mut diff = step >> 3;
    if nibble & 1 != 0 {
        diff += step >> 2;
    }
    if nibble & 2 != 0 {
        diff += step >> 1;
    }
    if nibble & 4 != 0 {
        diff += step;
    }
    let predicted = if nibble & 8 != 0 {
        i32::from(state.predictor) - diff
    } else {
        i32::from(state.predictor) + diff
    };
    state.predictor = predicted.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    let index = i32::from(state.index) + i32::from(INDEX_TABLE[usize::from(nibble & 0x0F)]);
    state.index = index.clamp(0, 88) as u8;
    state.predictor
}

pub fn encode_sample(state: &mut AdpcmState, sample: i16) -> u8 {
    let mut step = STEP_TABLE[usize::from(state.index)];
    let mut diff = i32::from(sample) - i32::from(state.predictor);
    let mut nibble = 0_u8;
    if diff < 0 {
        nibble = 8;
        diff = -diff;
    }
    if diff >= step {
        nibble |= 4;
        diff -= step;
    }
    step >>= 1;
    if diff >= step {
        nibble |= 2;
        diff -= step;
    }
    step >>= 1;
    if diff >= step {
        nibble |= 1;
    }
    // Keep the encoder in lockstep with the decoder on the adapter.
    advance(state, nibble);
    nibble
}

pub fn decode_sample(state: &mut AdpcmState, nibble: u8) -> i16 {
    advance(state, nibble)
}

/// Encodes interleaved 16-bit stereo PCM (`[l, r, l, r, ...]`) into one chunk.
pub fn encode_chunk(
    left: &mut AdpcmState,
    right: &mut AdpcmState,
    interleaved: &[i16],
    rate: u8,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + interleaved.len() / 2);
    out.push(CODEC_IMA_STEREO);
    out.push(rate);
    out.extend_from_slice(&left.predictor.to_le_bytes());
    out.push(left.index);
    out.extend_from_slice(&right.predictor.to_le_bytes());
    out.push(right.index);
    for frame in interleaved.chunks_exact(2) {
        let low = encode_sample(left, frame[0]);
        let high = encode_sample(right, frame[1]);
        out.push(low | (high << 4));
    }
    out
}

/// Decodes a chunk back to interleaved stereo PCM (used by tests and tooling).
pub fn decode_chunk(payload: &[u8]) -> Option<(u8, Vec<i16>)> {
    if payload.len() < HEADER_LEN || payload[0] != CODEC_IMA_STEREO {
        return None;
    }
    if payload[4] > 88 || payload[7] > 88 {
        return None;
    }
    let mut left = AdpcmState {
        predictor: i16::from_le_bytes([payload[2], payload[3]]),
        index: payload[4],
    };
    let mut right = AdpcmState {
        predictor: i16::from_le_bytes([payload[5], payload[6]]),
        index: payload[7],
    };
    let mut out = Vec::with_capacity((payload.len() - HEADER_LEN) * 2);
    for &byte in &payload[HEADER_LEN..] {
        out.push(decode_sample(&mut left, byte & 0x0F));
        out.push(decode_sample(&mut right, byte >> 4));
    }
    Some((payload[1], out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, offset: usize) -> Vec<i16> {
        (0..frames)
            .flat_map(|i| {
                let t = (offset + i) as f64 / 48_000.0;
                [
                    (12_000.0 * (std::f64::consts::TAU * 1_000.0 * t).sin()) as i16,
                    (9_000.0 * (std::f64::consts::TAU * 440.0 * t).sin()) as i16,
                ]
            })
            .collect()
    }

    #[test]
    fn chunks_decode_independently_and_track_the_signal() {
        let (mut left, mut right) = (AdpcmState::default(), AdpcmState::default());
        for chunk_index in 0..5 {
            let pcm = tone(480, chunk_index * 480);
            let chunk = encode_chunk(&mut left, &mut right, &pcm, RATE_48000);
            assert_eq!(chunk.len(), HEADER_LEN + 480);
            let (rate, decoded) = decode_chunk(&chunk).expect("valid chunk");
            assert_eq!(rate, RATE_48000);
            if chunk_index > 0 {
                let worst = pcm
                    .iter()
                    .zip(&decoded)
                    .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                    .max()
                    .unwrap_or(0);
                assert!(worst < 2_500, "ADPCM error {worst}");
            }
        }
    }

    #[test]
    fn matches_the_firmware_decoder() {
        // Reference from the MOOSE30 firmware's m30_adpcm_decode_nibble() for
        // nibbles 0..16 from a zero state.
        let mut state = AdpcmState::default();
        let decoded: Vec<i16> = (0..16).map(|n| decode_sample(&mut state, n)).collect();
        assert_eq!(decoded, FIRMWARE_REFERENCE);
    }

    const FIRMWARE_REFERENCE: [i16; 16] = [
        0, 1, 4, 8, 15, 27, 47, 88, 82, 66, 41, 10, -28, -84, -181, -380,
    ];

    #[test]
    fn rejects_bad_headers() {
        assert!(decode_chunk(&[2, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(decode_chunk(&[1, 0, 0, 0, 89, 0, 0, 0]).is_none());
        assert!(decode_chunk(&[1, 0, 0]).is_none());
    }
}
