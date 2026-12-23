//! Pure-Rust software stereo audio mixer for decoded XNB/XWB assets.

use tr_assets::xnb::SoundEffect;
use tr_assets::xwb::{Codec, Entry};
use tr_core::Vec2;

/// Standard Microsoft ADPCM coefficient pairs stored in `WAVEFORMATEX` data.
const MS_ADPCM_COEFFS: [(i16, i16); 7] = [
    (256, 0),
    (512, -256),
    (0, 0),
    (192, 64),
    (240, 0),
    (460, -208),
    (392, -232),
];

/// Standard Microsoft ADPCM delta adaptation table.
const MS_ADPCM_ADAPTATION_TABLE: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
];

/// Decoded PCM audio, always interleaved with one or two channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioClip {
    /// Source sample rate in frames per second.
    pub sample_rate: u32,
    /// Channel count: 1 for mono, 2 for stereo.
    pub channels: u8,
    /// Interleaved signed 16-bit samples.
    pub samples: Vec<i16>,
}

impl AudioClip {
    /// Number of sample frames per channel.
    pub fn frames(&self) -> usize {
        match self.channels {
            2 => self.samples.len() / 2,
            _ => self.samples.len(),
        }
    }

    /// Duration of the clip in seconds.
    pub fn duration_seconds(&self) -> f32 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f32 / self.sample_rate as f32
        }
    }

    /// Decode an XNB `SoundEffect` into linear PCM.
    ///
    /// Supports 8-bit unsigned PCM, 16-bit little-endian PCM, IEEE float32
    /// PCM (`tag == 3`), and Microsoft ADPCM (`tag == 2`).
    pub fn from_sound_effect(sound: &SoundEffect) -> Result<Self, String> {
        let format = &sound.format;
        let channels = validate_channels(format.channels)?;
        if format.sample_rate == 0 {
            return Err("invalid audio sample rate: 0".into());
        }
        match format.tag {
            1 => decode_pcm(
                format.bits_per_sample,
                channels,
                format.sample_rate,
                &sound.data,
            ),
            2 => {
                let coeffs = parse_adpcm_extra(&format.extra);
                decode_ms_adpcm(
                    &sound.data,
                    channels,
                    format.sample_rate,
                    usize::from(format.block_align),
                    &coeffs,
                )
            }
            3 => decode_float32(channels, format.sample_rate, &sound.data),
            tag => Err(format!("unsupported sound format tag {tag}")),
        }
    }

    /// Decode an XWB wave bank entry into linear PCM.
    ///
    /// Supports PCM (8/16-bit) and standard Microsoft ADPCM. XMA and WMA are
    /// not decoded by the software mixer yet.
    pub fn from_xwb_entry(entry: &Entry<'_>) -> Result<Self, String> {
        let format = &entry.format;
        let channels = validate_channels(u16::from(format.channels))?;
        if format.sample_rate == 0 {
            return Err("invalid XWB sample rate: 0".into());
        }
        match format.codec {
            Codec::Pcm => decode_pcm(
                u16::from(format.bits_per_sample),
                channels,
                format.sample_rate,
                entry.data,
            ),
            Codec::Adpcm => decode_ms_adpcm(
                entry.data,
                channels,
                format.sample_rate,
                format.block_align as usize,
                &MS_ADPCM_COEFFS,
            ),
            Codec::Xma => Err("XMA audio decoding is not supported".into()),
            Codec::Wma => Err("WMA audio decoding is not supported".into()),
        }
    }
}

fn validate_channels(channels: u16) -> Result<u8, String> {
    match channels {
        1 | 2 => Ok(channels as u8),
        other => Err(format!("unsupported audio channel count: {other}")),
    }
}

fn decode_pcm(
    bits_per_sample: u16,
    channels: u8,
    sample_rate: u32,
    data: &[u8],
) -> Result<AudioClip, String> {
    let channels = usize::from(channels);
    let samples = match bits_per_sample {
        8 => {
            if data.len() % channels != 0 {
                return Err("8-bit PCM data is not frame aligned".into());
            }
            data.iter()
                .map(|&byte| (i16::from(byte) - 128) * 256)
                .collect()
        }
        16 => {
            if data.len() % (2 * channels) != 0 {
                return Err("16-bit PCM data is not frame aligned".into());
            }
            let mut samples = Vec::with_capacity(data.len() / 2);
            for pair in data.chunks_exact(2) {
                samples.push(i16::from_le_bytes([pair[0], pair[1]]));
            }
            samples
        }
        other => return Err(format!("unsupported PCM bit depth: {other}")),
    };
    Ok(AudioClip {
        sample_rate,
        channels: channels as u8,
        samples,
    })
}

fn decode_float32(channels: u8, sample_rate: u32, data: &[u8]) -> Result<AudioClip, String> {
    let channels_usize = usize::from(channels);
    if data.len() % (4 * channels_usize) != 0 {
        return Err("float32 PCM data is not frame aligned".into());
    }
    let mut samples = Vec::with_capacity(data.len() / 4);
    for quad in data.chunks_exact(4) {
        let sample = f32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]);
        let scaled = if sample.is_finite() {
            let clamped = sample.clamp(-1.0, 1.0);
            if clamped >= 0.0 {
                clamped * f32::from(i16::MAX)
            } else {
                clamped * 32768.0
            }
        } else {
            0.0
        };
        samples.push(scaled.round() as i16);
    }
    Ok(AudioClip {
        sample_rate,
        channels,
        samples,
    })
}

fn parse_adpcm_extra(extra: &[u8]) -> Vec<(i16, i16)> {
    if extra.len() < 4 {
        return MS_ADPCM_COEFFS.to_vec();
    }
    let num_coeffs = usize::from(u16::from_le_bytes([extra[2], extra[3]]));
    if num_coeffs == 0 {
        return MS_ADPCM_COEFFS.to_vec();
    }
    let needed = 4 + num_coeffs * 4;
    if extra.len() < needed {
        return MS_ADPCM_COEFFS.to_vec();
    }
    extra[4..needed]
        .chunks_exact(4)
        .map(|pair| {
            (
                i16::from_le_bytes([pair[0], pair[1]]),
                i16::from_le_bytes([pair[2], pair[3]]),
            )
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct AdpcmState {
    coeff1: i32,
    coeff2: i32,
    delta: i32,
    sample1: i32,
    sample2: i32,
}

impl AdpcmState {
    fn with_coeffs(
        predictor: usize,
        delta: i16,
        sample1: i16,
        sample2: i16,
        coeffs: &[(i16, i16)],
    ) -> Option<Self> {
        let &(coeff1, coeff2) = coeffs.get(predictor)?;
        Some(Self {
            coeff1: i32::from(coeff1),
            coeff2: i32::from(coeff2),
            delta: i32::from(delta),
            sample1: i32::from(sample1),
            sample2: i32::from(sample2),
        })
    }

    fn expand(&mut self, nibble: u8) -> i16 {
        let signed = if nibble & 0x08 != 0 {
            i32::from(nibble) - 16
        } else {
            i32::from(nibble)
        };
        let predictor =
            (self.sample1 * self.coeff1 + self.sample2 * self.coeff2) / 256 + signed * self.delta;
        let sample = predictor.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        self.sample2 = self.sample1;
        self.sample1 = sample;
        self.delta = (MS_ADPCM_ADAPTATION_TABLE[usize::from(nibble)] * self.delta) >> 8;
        if self.delta < 16 {
            self.delta = 16;
        }
        sample as i16
    }
}

fn decode_ms_adpcm(
    data: &[u8],
    channels: u8,
    sample_rate: u32,
    block_align: usize,
    coeffs: &[(i16, i16)],
) -> Result<AudioClip, String> {
    let channel_count = usize::from(channels);
    let header_bytes = 7 * channel_count;
    if block_align < header_bytes || block_align == 0 {
        return Err("invalid ADPCM block alignment".into());
    }
    if coeffs.is_empty() {
        return Err("ADPCM coefficient table is empty".into());
    }
    if !data.is_empty() && data.len() % block_align != 0 {
        return Err("ADPCM data is not block aligned".into());
    }
    let payload_bytes = block_align - header_bytes;
    if payload_bytes % channel_count != 0 {
        return Err("ADPCM block payload is not channel aligned".into());
    }
    let bytes_per_channel = payload_bytes / channel_count;
    let block_samples = 2 + bytes_per_channel * 2;

    let mut samples = Vec::with_capacity(
        (data.len() / block_align.max(1)).saturating_mul(block_samples * channel_count),
    );
    for block in data.chunks_exact(block_align) {
        let mut states = Vec::with_capacity(channel_count);
        for channel in 0..channel_count {
            let base = channel * 7;
            let predictor = block[base];
            let delta = i16::from_le_bytes([block[base + 1], block[base + 2]]);
            let sample1 = i16::from_le_bytes([block[base + 3], block[base + 4]]);
            let sample2 = i16::from_le_bytes([block[base + 5], block[base + 6]]);
            if delta <= 0 {
                return Err("invalid ADPCM block delta".into());
            }
            let state =
                AdpcmState::with_coeffs(usize::from(predictor), delta, sample1, sample2, coeffs)
                    .ok_or_else(|| "ADPCM predictor out of range".to_string())?;
            states.push(state);
        }

        // The header carries the first two samples per channel. Sample2 is
        // older and is emitted first, then sample1.
        for state in &states {
            samples.push(state.sample2 as i16);
        }
        for state in &states {
            samples.push(state.sample1 as i16);
        }

        let payload = &block[header_bytes..];
        for pair_index in 0..bytes_per_channel {
            let mut first = [0i16; 2];
            let mut second = [0i16; 2];
            for channel in 0..channel_count {
                let byte = payload[pair_index * channel_count + channel];
                let high = states[channel].expand(byte >> 4);
                let low = states[channel].expand(byte & 0x0f);
                first[channel] = high;
                second[channel] = low;
            }
            for &value in &first[..channel_count] {
                samples.push(value);
            }
            for &value in &second[..channel_count] {
                samples.push(value);
            }
        }
    }

    Ok(AudioClip {
        sample_rate,
        channels,
        samples,
    })
}

/// Parameters for a single sound effect playback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayParams {
    /// Linear playback gain.
    pub volume: f32,
    /// Pitch multiplier relative to the clip's native sample rate.
    pub pitch_ratio: f32,
    /// Stereo balance from -1.0 (full left) through 0.0 (center) to 1.0.
    pub pan: f32,
    /// Whether playback repeats seamlessly when reaching the end.
    pub looping: bool,
}

impl PlayParams {
    /// Default playback: full volume, native pitch, centered, one-shot.
    pub fn new() -> Self {
        Self {
            volume: 1.0,
            pitch_ratio: 1.0,
            pan: 0.0,
            looping: false,
        }
    }

    /// Build spatialized parameters from a listener and source position.
    ///
    /// Volume falls off linearly with distance and reaches zero at
    /// `max_distance`.
    pub fn spatial(listener: Vec2, source: Vec2, max_distance: f32, base_volume: f32) -> Self {
        let delta = source - listener;
        let distance = delta.length_squared().sqrt();
        if !max_distance.is_finite() || max_distance <= 0.0 || !distance.is_finite() {
            return Self {
                volume: 0.0,
                ..Self::new()
            };
        }
        let falloff = (1.0 - distance / max_distance).clamp(0.0, 1.0);
        let pan = (delta.x / max_distance).clamp(-1.0, 1.0);
        Self {
            volume: (base_volume * falloff).max(0.0),
            pan,
            ..Self::new()
        }
    }
}

impl Default for PlayParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Handle to a registered clip inside an [`AudioMixer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SoundClipId(pub usize);

#[derive(Debug, Clone)]
struct Voice {
    clip: SoundClipId,
    params: PlayParams,
    position: f64,
    order: u64,
    finished: bool,
}

#[derive(Debug, Clone)]
struct MusicSlot {
    clip: SoundClipId,
    position: f64,
    gain: f32,
    target_gain: f32,
    gain_step: f32,
    finished: bool,
}

/// Software stereo mixer with SFX voices and crossfading background music.
#[derive(Debug, Clone)]
pub struct AudioMixer {
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// Maximum number of concurrent sound effect voices.
    pub max_voices: usize,
    /// Master output volume in `0.0..=1.0`.
    pub master_volume: f32,
    /// Sound effect bus volume in `0.0..=1.0`.
    pub sfx_volume: f32,
    /// Music bus volume in `0.0..=1.0`.
    pub music_volume: f32,
    clips: Vec<AudioClip>,
    voices: Vec<Voice>,
    music: Vec<MusicSlot>,
    next_order: u64,
}

impl AudioMixer {
    /// Create a mixer at 44.1 kHz with 32 SFX voices and full bus volumes.
    pub fn new() -> Self {
        Self {
            sample_rate: 44_100,
            max_voices: 32,
            master_volume: 1.0,
            sfx_volume: 1.0,
            music_volume: 1.0,
            clips: Vec::new(),
            voices: Vec::new(),
            music: Vec::new(),
            next_order: 0,
        }
    }

    /// Create a mixer configured for a specific output sample rate.
    pub fn with_sample_rate(sample_rate: u32) -> Self {
        let mut mixer = Self::new();
        mixer.sample_rate = sample_rate.max(1);
        mixer
    }

    /// Output sample rate in Hz.
    pub fn output_sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Update the output sample rate.
    pub fn set_output_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.max(1);
    }

    /// Maximum number of concurrent SFX voices.
    pub fn max_voices(&self) -> usize {
        self.max_voices
    }

    /// Update the maximum number of concurrent SFX voices.
    pub fn set_max_voices(&mut self, max_voices: usize) {
        self.max_voices = max_voices;
    }

    /// Master output volume.
    pub fn master_volume(&self) -> f32 {
        sanitize_volume(self.master_volume)
    }

    /// Set master output volume, clamped to `0.0..=1.0`.
    pub fn set_master_volume(&mut self, volume: f32) {
        self.master_volume = sanitize_volume(volume);
    }

    /// Sound effect bus volume.
    pub fn sfx_volume(&self) -> f32 {
        sanitize_volume(self.sfx_volume)
    }

    /// Set sound effect bus volume, clamped to `0.0..=1.0`.
    pub fn set_sfx_volume(&mut self, volume: f32) {
        self.sfx_volume = sanitize_volume(volume);
    }

    /// Music bus volume.
    pub fn music_volume(&self) -> f32 {
        sanitize_volume(self.music_volume)
    }

    /// Set music bus volume, clamped to `0.0..=1.0`.
    pub fn set_music_volume(&mut self, volume: f32) {
        self.music_volume = sanitize_volume(volume);
    }

    /// Register a decoded clip and return its handle.
    pub fn register_clip(&mut self, clip: AudioClip) -> SoundClipId {
        let id = SoundClipId(self.clips.len());
        self.clips.push(clip);
        id
    }

    /// Number of currently active SFX voices.
    pub fn active_voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Start playing a sound effect. Returns `false` if the clip is invalid or
    /// no voice capacity is available.
    pub fn play_sfx(&mut self, clip: SoundClipId, params: PlayParams) -> bool {
        let Some(registered) = self.clips.get(clip.0) else {
            return false;
        };
        if registered.frames() == 0 || self.max_voices == 0 {
            return false;
        }
        if self.voices.len() >= self.max_voices {
            if let Some((index, _)) = self
                .voices
                .iter()
                .enumerate()
                .min_by_key(|(_, voice)| voice.order)
            {
                self.voices.swap_remove(index);
            }
        }
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.voices.push(Voice {
            clip,
            params,
            position: 0.0,
            order,
            finished: false,
        });
        true
    }

    /// Stop all active sound effects.
    pub fn stop_all_sfx(&mut self) {
        self.voices.clear();
    }

    /// Set the looping music track, crossfading over `fade_seconds`.
    ///
    /// Passing `None` fades the current music out. A non-positive fade
    /// switches immediately.
    pub fn set_music_track(&mut self, clip: Option<SoundClipId>, fade_seconds: f32) {
        let valid_clip = clip.filter(|id| {
            self.clips
                .get(id.0)
                .is_some_and(|registered| registered.frames() > 0)
        });
        if !fade_seconds.is_finite() || fade_seconds <= 0.0 {
            self.music.clear();
            if let Some(id) = valid_clip {
                self.music.push(MusicSlot {
                    clip: id,
                    position: 0.0,
                    gain: 1.0,
                    target_gain: 1.0,
                    gain_step: 0.0,
                    finished: false,
                });
            }
            return;
        }

        let output_rate = self.sample_rate.max(1) as f32;
        let fade_frames = (fade_seconds * output_rate).round().max(1.0);
        for slot in &mut self.music {
            slot.target_gain = 0.0;
            slot.gain_step = -slot.gain / fade_frames;
        }
        self.music.retain(|slot| slot.gain > 0.0);
        if let Some(id) = valid_clip {
            self.music.push(MusicSlot {
                clip: id,
                position: 0.0,
                gain: 0.0,
                target_gain: 1.0,
                gain_step: 1.0 / fade_frames,
                finished: false,
            });
        }
    }

    /// Render interleaved stereo signed 16-bit PCM frames into `output`.
    ///
    /// The output slice is interpreted as `[left, right, ...]`. An odd trailing
    /// sample, if present, is written as silence.
    pub fn mix_frames(&mut self, output: &mut [i16]) {
        let frames = output.len() / 2;
        if output.len() % 2 == 1 {
            output[output.len() - 1] = 0;
        }
        if frames == 0 {
            return;
        }

        let output_rate = self.sample_rate.max(1) as f64;
        let master = sanitize_volume(self.master_volume);
        let sfx_bus = sanitize_volume(self.sfx_volume);
        let music_bus = sanitize_volume(self.music_volume);

        for frame in 0..frames {
            let mut mix_left = 0.0f32;
            let mut mix_right = 0.0f32;

            for voice in &mut self.voices {
                let Some(clip) = self.clips.get(voice.clip.0) else {
                    voice.finished = true;
                    continue;
                };
                let clip_frames = clip.frames();
                if clip_frames == 0 {
                    voice.finished = true;
                    continue;
                }
                let looping = voice.params.looping;
                if !looping && voice.position >= clip_frames as f64 {
                    voice.finished = true;
                    continue;
                }
                let (raw_left, raw_right) = interpolated_frame(clip, voice.position, looping);
                let (pan_left, pan_right) = apply_pan(raw_left, raw_right, voice.params.pan);
                let volume = if voice.params.volume.is_finite() {
                    voice.params.volume.max(0.0) * sfx_bus
                } else {
                    0.0
                };
                mix_left += pan_left * volume;
                mix_right += pan_right * volume;

                let pitch = if voice.params.pitch_ratio.is_finite() {
                    voice.params.pitch_ratio.clamp(0.01, 16.0)
                } else {
                    1.0
                };
                let source_rate = clip.sample_rate.max(1) as f64;
                voice.position += (source_rate / output_rate) * f64::from(pitch);
                if looping {
                    let total = clip_frames as f64;
                    if voice.position >= total {
                        voice.position %= total;
                    }
                } else if voice.position >= clip_frames as f64 {
                    voice.finished = true;
                }
            }

            for index in 0..self.music.len() {
                let clip_id = self.music[index].clip;
                let position = self.music[index].position;
                let gain = self.music[index].gain;
                let Some(clip) = self.clips.get(clip_id.0) else {
                    self.music[index].finished = true;
                    continue;
                };
                let clip_frames = clip.frames();
                if clip_frames == 0 {
                    self.music[index].finished = true;
                    continue;
                }
                let (left, right) = interpolated_frame(clip, position, true);
                let volume = gain * music_bus;
                mix_left += left * volume;
                mix_right += right * volume;

                let source_rate = clip.sample_rate.max(1) as f64;
                let mut new_position = position + source_rate / output_rate;
                let total = clip_frames as f64;
                if new_position >= total {
                    new_position %= total;
                }
                let slot = &mut self.music[index];
                slot.position = new_position;
                if slot.gain_step != 0.0 {
                    slot.gain += slot.gain_step;
                    if slot.target_gain > 0.0 && slot.gain >= 1.0 {
                        slot.gain = 1.0;
                        slot.gain_step = 0.0;
                    } else if slot.target_gain <= 0.0 && slot.gain <= 0.0 {
                        slot.gain = 0.0;
                        slot.gain_step = 0.0;
                        slot.finished = true;
                    }
                }
            }

            output[frame * 2] = saturate_i16(mix_left * master);
            output[frame * 2 + 1] = saturate_i16(mix_right * master);
        }

        self.voices.retain(|voice| !voice.finished);
        self.music.retain(|slot| !slot.finished);
    }
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_nan() {
        0.0
    } else {
        volume.clamp(0.0, 1.0)
    }
}

fn interpolated_frame(clip: &AudioClip, position: f64, looping: bool) -> (f32, f32) {
    let frames = clip.frames();
    if frames == 0 {
        return (0.0, 0.0);
    }
    let base = position.floor();
    let frac = (position - base) as f32;
    let index = base as isize;
    let (index0, index1) = if looping {
        let frame_count = frames as isize;
        let i0 = index.rem_euclid(frame_count) as usize;
        let i1 = (i0 + 1) % frames;
        (i0, i1)
    } else {
        let i0 = index.clamp(0, frames as isize - 1) as usize;
        let i1 = (i0 + 1).min(frames - 1);
        (i0, i1)
    };

    if clip.channels == 2 {
        let left_offset0 = index0 * 2;
        let right_offset0 = left_offset0 + 1;
        let left_offset1 = index1 * 2;
        let right_offset1 = left_offset1 + 1;
        let l0 = f32::from(clip.samples[left_offset0]);
        let r0 = f32::from(clip.samples[right_offset0]);
        let l1 = f32::from(clip.samples[left_offset1]);
        let r1 = f32::from(clip.samples[right_offset1]);
        (l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac)
    } else {
        let s0 = f32::from(clip.samples[index0]);
        let s1 = f32::from(clip.samples[index1]);
        let sample = s0 + (s1 - s0) * frac;
        (sample, sample)
    }
}

fn apply_pan(left: f32, right: f32, pan: f32) -> (f32, f32) {
    let pan = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if pan < 0.0 {
        (left, right * (1.0 + pan))
    } else {
        (left * (1.0 - pan), right)
    }
}

fn saturate_i16(sample: f32) -> i16 {
    if sample.is_nan() {
        return 0;
    }
    if sample >= f32::from(i16::MAX) {
        i16::MAX
    } else if sample <= f32::from(i16::MIN) {
        i16::MIN
    } else {
        sample.round() as i16
    }
}

/// Encode interleaved signed 16-bit samples as a canonical RIFF/WAVE file.
pub fn encode_wav_pcm16(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data_bytes = samples.len() * 2;
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate
        .saturating_mul(u32::from(channels))
        .saturating_mul(2);
    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32.wrapping_add(data_bytes as u32)).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_assets::xnb::WaveFormat;
    use tr_assets::xwb::MiniFormat;

    fn sound_effect(
        tag: u16,
        channels: u16,
        sample_rate: u32,
        block_align: u16,
        bits_per_sample: u16,
        extra: Vec<u8>,
        data: Vec<u8>,
    ) -> SoundEffect {
        SoundEffect {
            format: WaveFormat {
                tag,
                channels,
                sample_rate,
                bytes_per_second: sample_rate * u32::from(block_align),
                block_align,
                bits_per_sample,
                extra,
            },
            data,
            loop_start: 0,
            loop_length: 0,
            duration_ms: 0,
        }
    }

    #[test]
    fn decodes_pcm8_pcm16_and_float32() {
        let pcm8 = sound_effect(1, 1, 8000, 1, 8, Vec::new(), vec![0, 128, 255]);
        let clip8 = AudioClip::from_sound_effect(&pcm8).unwrap();
        assert_eq!(clip8.sample_rate, 8000);
        assert_eq!(clip8.channels, 1);
        assert_eq!(clip8.samples, vec![-32768, 0, 32512]);

        let pcm16_data = [0x34, 0x12, 0xfe, 0xff];
        let pcm16 = sound_effect(1, 1, 22050, 2, 16, Vec::new(), pcm16_data.to_vec());
        let clip16 = AudioClip::from_sound_effect(&pcm16).unwrap();
        assert_eq!(clip16.samples, vec![0x1234, -2]);

        let mut float_data = Vec::new();
        for value in [0.5f32, -0.5, 1.5, -1.5] {
            float_data.extend_from_slice(&value.to_le_bytes());
        }
        let float32 = sound_effect(3, 1, 44100, 4, 32, Vec::new(), float_data);
        let clip_f32 = AudioClip::from_sound_effect(&float32).unwrap();
        assert_eq!(clip_f32.samples[0], 16384);
        assert_eq!(clip_f32.samples[1], -16384);
        assert_eq!(clip_f32.samples[2], 32767);
        assert_eq!(clip_f32.samples[3], -32768);

        let stereo = sound_effect(
            1,
            2,
            44100,
            4,
            16,
            Vec::new(),
            [10i16, -10, 20, -20]
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect(),
        );
        let clip_stereo = AudioClip::from_sound_effect(&stereo).unwrap();
        assert_eq!(clip_stereo.channels, 2);
        assert_eq!(clip_stereo.samples, vec![10, -10, 20, -20]);
        assert_eq!(clip_stereo.frames(), 2);
    }

    #[test]
    fn decodes_synthetic_ms_adpcm_block() {
        // Mono block with predictor 0 (256, 0), delta 16, sample1=100, sample2=200
        // Data bytes 0x00, 0x10 -> nibbles 0,0,1,0.
        let block = [
            0u8, // predictor 0
            16, 0, // delta 16
            100, 0, // sample1 100 (newer)
            200, 0, // sample2 200 (older)
            0x00, 0x10,
        ];
        let sound = sound_effect(2, 1, 22050, 9, 4, Vec::new(), block.to_vec());
        let clip = AudioClip::from_sound_effect(&sound).unwrap();
        // Header samples: sample2=200 then sample1=100.
        // nibble 0: predictor = (100*256 + 200*0)/256 = 100 -> 100
        // nibble 0: predictor = (100*256 + 100*0)/256 = 100 -> 100
        // nibble 1: predictor = 100 + 16 = 116
        // nibble 0: predictor = (116*256 + 100*0)/256 = 116
        assert_eq!(clip.samples, vec![200, 100, 100, 100, 116, 116]);

        // XWB entry uses the standard coefficient table.
        let format = MiniFormat {
            raw: 0,
            codec: Codec::Adpcm,
            channels: 1,
            sample_rate: 22050,
            block_align: 9,
            bits_per_sample: 4,
        };
        let entry = Entry {
            flags: 0,
            format,
            duration_samples: None,
            offset: 0,
            data: &block,
            loop_start: 0,
            loop_length: 0,
            name: None,
        };
        let from_xwb = AudioClip::from_xwb_entry(&entry).unwrap();
        assert_eq!(from_xwb.samples, clip.samples);
    }

    #[test]
    fn xwb_rejects_compressed_codecs() {
        let base = MiniFormat {
            raw: 0,
            codec: Codec::Xma,
            channels: 2,
            sample_rate: 48000,
            block_align: 4,
            bits_per_sample: 16,
        };
        let xma = Entry {
            flags: 0,
            format: base,
            duration_samples: None,
            offset: 0,
            data: &[],
            loop_start: 0,
            loop_length: 0,
            name: None,
        };
        assert!(AudioClip::from_xwb_entry(&xma).is_err());

        let wma = Entry {
            flags: 0,
            format: MiniFormat {
                codec: Codec::Wma,
                ..base
            },
            duration_samples: None,
            offset: 0,
            data: &[],
            loop_start: 0,
            loop_length: 0,
            name: None,
        };
        assert!(AudioClip::from_xwb_entry(&wma).is_err());
    }

    #[test]
    fn stereo_pan_left_center_right() {
        for (pan, expected_left, expected_right) in
            [(-1.0, 1000, 0), (0.0, 1000, 1000), (1.0, 0, 1000)]
        {
            let mut mixer = AudioMixer::with_sample_rate(44100);
            let clip = mixer.register_clip(AudioClip {
                sample_rate: 44100,
                channels: 1,
                samples: vec![1000],
            });
            assert!(mixer.play_sfx(
                clip,
                PlayParams {
                    pan,
                    ..PlayParams::default()
                }
            ));
            let mut out = [0i16; 2];
            mixer.mix_frames(&mut out);
            assert_eq!(out, [expected_left, expected_right]);
        }
    }

    #[test]
    fn pitch_two_x_fast_forwards_samples() {
        let mut mixer = AudioMixer::with_sample_rate(44100);
        let clip = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 1,
            samples: vec![0, 1000, 2000, 3000, 4000],
        });
        assert!(mixer.play_sfx(
            clip,
            PlayParams {
                pitch_ratio: 2.0,
                ..PlayParams::default()
            }
        ));
        let mut out = [0i16; 6];
        mixer.mix_frames(&mut out);
        assert_eq!(out, [0, 0, 2000, 2000, 4000, 4000]);

        // Half-speed playback uses linear interpolation between samples.
        let mut mixer = AudioMixer::with_sample_rate(44100);
        let clip = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 1,
            samples: vec![0, 1000, 2000],
        });
        mixer.play_sfx(
            clip,
            PlayParams {
                pitch_ratio: 0.5,
                ..PlayParams::default()
            },
        );
        let mut out = [0i16; 6];
        mixer.mix_frames(&mut out);
        assert_eq!(out, [0, 0, 500, 500, 1000, 1000]);
    }

    #[test]
    fn spatial_attenuation_falls_off_with_distance() {
        let listener = Vec2::new(10.0, 20.0);
        let near = PlayParams::spatial(listener, listener, 100.0, 0.8);
        assert!((near.volume - 0.8).abs() < 1e-6);
        assert!((near.pan).abs() < 1e-6);

        let half = PlayParams::spatial(listener, Vec2::new(60.0, 20.0), 100.0, 0.8);
        assert!((half.volume - 0.4).abs() < 1e-6);
        assert!((half.pan - 0.5).abs() < 1e-6);

        let far = PlayParams::spatial(listener, Vec2::new(210.0, 20.0), 100.0, 0.8);
        assert_eq!(far.volume, 0.0);

        let mut mixer = AudioMixer::with_sample_rate(44100);
        let clip = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 1,
            samples: vec![10000],
        });
        mixer.play_sfx(clip, half);
        let mut out = [0i16; 2];
        mixer.mix_frames(&mut out);
        // half volume 0.4 and pan 0.5: left 0.5*10000, right 0.4*10000.
        assert_eq!(out[0], 2000);
        assert_eq!(out[1], 4000);
    }

    #[test]
    fn multi_voice_saturation_clamps_without_wrap() {
        let mut mixer = AudioMixer::with_sample_rate(44100);
        let loud = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 1,
            samples: vec![30000; 4],
        });
        for _ in 0..4 {
            mixer.play_sfx(
                loud,
                PlayParams {
                    volume: 1.0,
                    ..PlayParams::default()
                },
            );
        }
        let mut out = [0i16; 4];
        mixer.mix_frames(&mut out);
        assert_eq!(out, [i16::MAX, i16::MAX, i16::MAX, i16::MAX]);

        let quiet = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 1,
            samples: vec![-30000; 4],
        });
        mixer.stop_all_sfx();
        for _ in 0..4 {
            mixer.play_sfx(quiet, PlayParams::default());
        }
        mixer.mix_frames(&mut out);
        assert_eq!(out, [i16::MIN, i16::MIN, i16::MIN, i16::MIN]);
    }

    #[test]
    fn music_crossfades_and_loops_seamlessly() {
        let mut mixer = AudioMixer::with_sample_rate(1000);
        let track_a = mixer.register_clip(AudioClip {
            sample_rate: 1000,
            channels: 1,
            samples: vec![1000],
        });
        let track_b = mixer.register_clip(AudioClip {
            sample_rate: 1000,
            channels: 1,
            samples: vec![3000],
        });

        mixer.set_music_track(Some(track_a), 0.0);
        let mut initial = [0i16; 2];
        mixer.mix_frames(&mut initial);
        assert_eq!(initial, [1000, 1000]);

        // One second crossfade at 1000 Hz = 1000 output frames.
        mixer.set_music_track(Some(track_b), 1.0);
        let mut first_half = vec![0i16; 1000 * 2];
        mixer.mix_frames(&mut first_half);
        // Frame 0: A at 1.0, B at 0.0.
        assert_eq!(first_half[0], 1000);
        // Frame 500: A at ~0.5, B at ~0.5 -> 2000.
        assert!((first_half[500 * 2] - 2000).abs() <= 1);
        // Frame 999: A nearly gone, B nearly full.
        assert!(first_half[999 * 2] >= 2998);

        let mut after = [0i16; 2];
        mixer.mix_frames(&mut after);
        assert_eq!(after, [3000, 3000]);

        // Seamless looping: alternating clip wraps from last sample to first.
        let loop_clip = mixer.register_clip(AudioClip {
            sample_rate: 1000,
            channels: 1,
            samples: vec![1000, -1000],
        });
        mixer.set_music_track(Some(loop_clip), 0.0);
        let mut loop_out = [0i16; 8];
        mixer.mix_frames(&mut loop_out);
        assert_eq!(
            loop_out,
            [1000, 1000, -1000, -1000, 1000, 1000, -1000, -1000]
        );
    }

    #[test]
    fn wav_encoder_writes_valid_riff_header() {
        let samples = [0i16, 1234, -1234];
        let wav = encode_wav_pcm16(8000, 1, &samples);
        assert_eq!(wav.len(), 44 + samples.len() * 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 42);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 8000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 16000);
        assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(
            i16::from_le_bytes(wav[44..46].try_into().unwrap()),
            samples[0]
        );
        assert_eq!(
            i16::from_le_bytes(wav[46..48].try_into().unwrap()),
            samples[1]
        );
        assert_eq!(
            i16::from_le_bytes(wav[48..50].try_into().unwrap()),
            samples[2]
        );
    }
}
