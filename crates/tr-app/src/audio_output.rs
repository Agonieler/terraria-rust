//! Native output adapter. The stream callback owns a reference to the driver's
//! mixer, so registering a clip or starting a voice affects the next buffer.

use crate::{
    audio::{AudioClip, AudioMixer},
    game_driver::{DriverAudioBindings, DriverSound, GameDriver, MusicZone},
};
use cpal::{
    FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::sync::{Arc, Mutex};
use std::{fs, path::Path};
use tr_assets::{xnb, xwb};

pub(crate) fn load_bindings(driver: &mut GameDriver, content: &Path) {
    let mut bindings = DriverAudioBindings::new();
    for name in ["Sounds/Dig_0.xnb", "Wave Bank.xwb"] {
        let path = content.join(name);
        if !path.is_file() {
            continue;
        }
        let music = name.ends_with(".xwb");
        let clip = if music {
            first_track(&path)
        } else {
            sound(&path)
        };
        match clip {
            Ok(clip) => {
                let id = driver.mixer().register_clip(clip);
                if music {
                    driver.mixer().set_music_volume(0.5);
                    bindings.set_music(MusicZone::OverworldDay, Some(id));
                    bindings.set_music(MusicZone::OverworldNight, Some(id));
                } else {
                    bindings.set_sound(DriverSound::Dig, Some(id));
                    bindings.set_sound(DriverSound::Place, Some(id));
                }
            }
            Err(error) => eprintln!("Skipping {}: {error}", path.display()),
        }
    }
    driver.set_audio_bindings(bindings);
}

type ClipResult = Result<AudioClip, Box<dyn std::error::Error>>;

fn sound(path: &Path) -> ClipResult {
    let xnb::Asset::Sound(effect) = xnb::decode(&fs::read(path)?)?.asset else {
        return Err("expected SoundEffect".into());
    };
    Ok(AudioClip::from_sound_effect(&effect)?)
}

// Read only entry zero from the release's non-compact XACT bank. Loading
// the entire bank into memory would cost nearly half a GiB at mobile startup.
fn first_track(path: &Path) -> ClipResult {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path)?;
    let mut header = [0; 52];
    file.read_exact(&mut header)?;
    if &header[..4] != b"WBND" {
        return Err("invalid XWB signature".into());
    }
    let word = |data: &[u8], i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    let length = file.metadata()?.len();
    let segment = |index: usize, min| -> Result<u64, &'static str> {
        let offset = u64::from(word(&header, 12 + 8 * index));
        let size = word(&header, 16 + 8 * index);
        if offset < 52 || size < min || offset + u64::from(size) > length {
            return Err("invalid XWB segment");
        }
        Ok(offset)
    };
    file.seek(SeekFrom::Start(segment(0, 88)?))?;
    let mut bank = [0; 88];
    file.read_exact(&mut bank)?;
    if word(&bank, 4) == 0 {
        return Err("empty XWB".into());
    }
    if word(&bank, 0) & 0x20000 != 0 {
        let bytes = fs::read(path)?;
        let compact = xwb::decode(&bytes)?;
        return Ok(AudioClip::from_xwb_entry(&compact.entries[0])?);
    }
    if word(&bank, 72) < 24 {
        return Err("invalid XWB entry stride".into());
    }
    file.seek(SeekFrom::Start(segment(1, 24)?))?;
    let mut entry = [0; 24];
    file.read_exact(&mut entry)?;
    let format = xwb::MiniFormat::decode(word(&entry, 4))?;
    let offset = word(&entry, 8);
    let size = word(&entry, 12);
    let end = offset.checked_add(size).ok_or("XWB entry overflow")?;
    file.seek(SeekFrom::Start(segment(4, end)? + u64::from(offset)))?;
    let mut data = vec![0; size as usize];
    file.read_exact(&mut data)?;
    Ok(AudioClip::from_xwb_entry(&xwb::Entry {
        flags: (word(&entry, 0) & 15) as u8,
        format,
        duration_samples: Some(word(&entry, 0) >> 4),
        offset,
        data: &data,
        loop_start: word(&entry, 16),
        loop_length: word(&entry, 20),
        name: None,
    })?)
}

/// Dropping the handle stops playback and releases the device.
pub struct LiveAudioOutput {
    _stream: cpal::Stream,
}

impl LiveAudioOutput {
    pub fn try_start(mixer: Arc<Mutex<AudioMixer>>) -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no default audio output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        if config.channels == 0 || config.sample_rate == 0 {
            return Err("invalid audio device configuration".into());
        }
        mixer
            .lock()
            .map_err(|_| "audio mixer poisoned")?
            .set_output_sample_rate(config.sample_rate);
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, config, mixer),
            SampleFormat::I16 => build::<i16>(&device, config, mixer),
            SampleFormat::U16 => build::<u16>(&device, config, mixer),
            SampleFormat::I32 => build::<i32>(&device, config, mixer),
            format => return Err(format!("unsupported audio sample format {format:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream })
    }
}

fn build<T: SizedSample + FromSample<i16>>(
    device: &cpal::Device,
    config: StreamConfig,
    mixer: Arc<Mutex<AudioMixer>>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    device.build_output_stream(
        config,
        move |out: &mut [T], _| fill(&mixer, channels, out),
        |error| eprintln!("Audio stream: {error}"),
        None,
    )
}

fn fill<T: SizedSample + FromSample<i16>>(
    mixer: &Mutex<AudioMixer>,
    channels: usize,
    out: &mut [T],
) {
    // Keep callback memory bounded even for devices with variable buffer sizes.
    // Never wait on the application thread from a real-time audio callback.
    let Ok(mut mixer) = mixer.try_lock() else {
        out.fill(T::EQUILIBRIUM);
        return;
    };
    const FRAMES: usize = 512;
    let mut pcm = [0i16; FRAMES * 2];
    for block in out.chunks_mut(FRAMES * channels) {
        let frames = block.len() / channels;
        mixer.mix_frames(&mut pcm[..2 * frames]);
        let mut output = block.chunks_exact_mut(channels);
        for (frame, pair) in output.by_ref().zip(pcm.chunks_exact(2)) {
            if channels == 1 {
                frame[0] = T::from_sample(((i32::from(pair[0]) + i32::from(pair[1])) / 2) as i16);
            } else {
                frame[0] = T::from_sample(pair[0]);
                frame[1] = T::from_sample(pair[1]);
                frame[2..].fill(T::EQUILIBRIUM);
            }
        }
        output.into_remainder().fill(T::EQUILIBRIUM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioClip;

    #[test]
    fn output_maps_channels_formats_and_multiple_blocks_without_hardware() {
        let mut mixer = AudioMixer::new();
        let clip = mixer.register_clip(AudioClip {
            sample_rate: 44100,
            channels: 2,
            samples: vec![-16384, 8192],
        });
        mixer.set_music_track(Some(clip), 0.);
        let mixer = Mutex::new(mixer);
        let mut stereo = [0i16; 1026];
        fill(&mixer, 2, &mut stereo);
        assert!(stereo.chunks_exact(2).all(|p| p == [-16384, 8192]));
        let mut mono = [0f32; 1];
        fill(&mixer, 1, &mut mono);
        assert_eq!(mono, [-0.125]);
        let mut surround = [0u16; 4];
        fill(&mixer, 4, &mut surround);
        assert_eq!(surround, [16384, 40960, 32768, 32768]);
        let _busy = mixer.lock().unwrap();
        fill(&mixer, 4, &mut surround);
        assert_eq!(surround, [32768; 4]);
    }
}
