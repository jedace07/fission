// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Plays sounds from the project's sound bank.

mod output;

use std::io::Cursor;
use std::num::NonZero;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use eframe::egui;
use fission_core::Project;
use rodio::Source;

use output::Output;

/// Number of bars the waveform is summarized to.
const PEAKS: usize = 512;

/// A fully decoded sound, in interleaved 16-bit samples.
pub struct Clip {
    channels: usize,
    rate: u32,
    samples: Vec<i16>,
    /// Loudest sample of each slice of the sound, from 0 to 1.
    pub peaks: Vec<f32>,
}

impl Clip {
    /// Decodes at most `length` sample frames of an audio file.
    fn decode(
        data: impl AsRef<[u8]> + Send + Sync + 'static,
        length: usize,
    ) -> Result<Self, String> {
        let source = rodio::Decoder::new(Cursor::new(data)).map_err(|e| e.to_string())?;
        let stored = usize::from(source.channels().get());
        let rate = source.sample_rate().get();
        let channels = stored.min(2);
        // Anything past the first two channels is left out.
        let samples: Vec<i16> = source
            .take(length.saturating_mul(stored))
            .enumerate()
            .filter(|(i, _)| i % stored < channels)
            .map(|(_, s)| (s * 32768.0) as i16)
            .collect();
        if samples.len() < channels {
            return Err("the sound is empty".into());
        }
        let peaks = peaks(&samples);
        Ok(Self {
            channels,
            rate,
            samples,
            peaks,
        })
    }

    const fn len(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn duration(&self) -> Duration {
        self.time_at(self.len())
    }

    fn time_at(&self, position: usize) -> Duration {
        Duration::from_secs_f64(position as f64 / f64::from(self.rate))
    }
}

fn peaks(samples: &[i16]) -> Vec<f32> {
    samples
        .chunks(samples.len().div_ceil(PEAKS))
        .map(|slice| {
            let peak = slice.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            f32::from(peak) / 32768.0
        })
        .collect()
}

fn load(project: &Project, index: usize) -> Result<Clip, String> {
    let sound = project
        .decode_sound_by_index(index)
        .map_err(|e| e.to_string())?;
    match sound.extension {
        "mid" => Err("MIDI music can't be played here".into()),
        "wav" => decode_wav(sound.data),
        _ => Clip::decode(sound.data, usize::MAX),
    }
}

/// Zero-copy shared byte buffer for `rodio::Decoder`, which requires `'static`.
struct SharedBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn decode_wav(data: Vec<u8>) -> Result<Clip, String> {
    let data = Arc::new(data);
    if let Some(wav) = Wav::parse(&data)
        && let Some((padded, length)) = wav.pad_adpcm()
    {
        return Clip::decode(padded, length);
    }
    Clip::decode(SharedBytes(Arc::clone(&data)), usize::MAX).or_else(|err| {
        let Some(wav) = Wav::parse(&data) else {
            return Err(err);
        };
        Clip::decode(wav.rebuild(wav.data), usize::MAX)
    })
}

/// The parts of a WAV file that matter for playback.
struct Wav<'a> {
    format: &'a [u8],
    data: &'a [u8],
}

impl<'a> Wav<'a> {
    const PCM: u16 = 1;
    const MS_ADPCM: u16 = 2;

    fn parse(file: &'a [u8]) -> Option<Self> {
        let mut rest = file.get(12..)?;
        let mut format: Option<&[u8]> = None;
        while let Some((header, body)) = rest.split_first_chunk::<8>() {
            let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            // Some files end before their last chunk does.
            let content = &body[..size.min(body.len())];
            match &header[..4] {
                b"fmt " if content.len() >= 16 => format = Some(content),
                b"data" => {
                    let data = content;
                    return format.map(|format| Self { format, data });
                }
                _ => {}
            }
            // Chunks are padded to an even size.
            rest = body.get(size.checked_add(size % 2)?..)?;
        }
        None
    }

    fn format_field(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.format[offset], self.format[offset + 1]])
    }

    /// Writes a file with the same format and correct sizes. Windows plays files whose sizes are
    /// wrong or whose format has extra bytes, but the decoder doesn't.
    fn rebuild(&self, data: &[u8]) -> Vec<u8> {
        let format = match self.format_field(0) {
            Self::PCM => &self.format[..16],
            _ => self.format,
        };
        let mut out = Vec::with_capacity(data.len() + format.len() + 28);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((20 + format.len() + data.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        for (id, chunk) in [(b"fmt ", format), (b"data", data)] {
            out.extend_from_slice(id);
            out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out
    }

    /// Completes the last block of Microsoft ADPCM, which the decoder would drop otherwise.
    /// Returns the file and the number of sample frames it had without the padding.
    fn pad_adpcm(&self) -> Option<(Vec<u8>, usize)> {
        /// Each channel's state at the start of a block holds its first two samples.
        const STATE: usize = 7;
        let channels = usize::from(self.format_field(2));
        let block = usize::from(self.format_field(12));
        if self.format_field(0) != Self::MS_ADPCM || channels == 0 || block <= STATE * channels {
            return None;
        }
        let frames_in = |bytes: usize| match bytes.checked_sub(STATE * channels) {
            Some(nibbles) => nibbles * 2 / channels + 2,
            None => 0,
        };
        let partial = self.data.len() % block;
        let length = self.data.len() / block * frames_in(block) + frames_in(partial);
        let mut data = self.data.to_vec();
        data.resize(data.len().next_multiple_of(block), 0);
        Some((self.rebuild(&data), length))
    }
}

/// Whether a sound can be played.
#[cfg(test)]
pub fn check(project: &Project, index: usize) -> Result<(), String> {
    load(project, index).map(|_| ())
}

const NO_SEEK: usize = usize::MAX;

/// Playback state shared with the audio thread.
struct Voice {
    clip: Clip,
    /// Next sample frame to play. Counts on through the silence after the end.
    position: AtomicUsize,
    /// Position requested by the user, or [`NO_SEEK`].
    seek: AtomicUsize,
    /// Volume from 0 to 1, stored as bits.
    volume: AtomicU32,
    looping: AtomicBool,
}

impl Voice {
    /// Silence played after the sound, as a fraction of a second. Longer than any output buffers.
    const TAILS_PER_SECOND: usize = 5;

    /// Writes the next samples, or silence after the end.
    fn fill(&self, out: &mut [i16]) {
        let length = self.clip.len();
        let mut position = match self.seek.swap(NO_SEEK, Ordering::AcqRel) {
            NO_SEEK => self.position.load(Ordering::Acquire),
            target => target,
        };
        let volume = f32::from_bits(self.volume.load(Ordering::Relaxed));
        // Loudness is perceived roughly logarithmically, so a squared slider feels even.
        let gain = volume * volume;
        for frame in out.chunks_mut(self.clip.channels) {
            if position >= length && self.looping.load(Ordering::Relaxed) {
                position = 0;
            }
            if position >= length {
                frame.fill(0);
                position = position.saturating_add(1);
                continue;
            }
            let start = position * self.clip.channels;
            for (out, sample) in frame.iter_mut().zip(&self.clip.samples[start..]) {
                *out = (f32::from(*sample) * gain) as i16;
            }
            position += 1;
        }
        self.position.store(position, Ordering::Release);
    }

    /// True once the sound and its trailing silence have played out and no seek is pending.
    fn is_ended(&self) -> bool {
        let tail = (self.clip.rate as usize / Self::TAILS_PER_SECOND).max(1);
        self.seek.load(Ordering::Acquire) == NO_SEEK
            && self.position.load(Ordering::Acquire) >= self.clip.len().saturating_add(tail)
    }

    fn position(&self) -> usize {
        match self.seek.load(Ordering::Acquire) {
            NO_SEEK => self.position.load(Ordering::Acquire).min(self.clip.len()),
            target => target,
        }
    }

    const fn channels(&self) -> NonZero<u16> {
        if self.clip.channels == 1 {
            NonZero::<u16>::MIN
        } else {
            NonZero::new(2).unwrap()
        }
    }
}

enum State {
    Empty,
    Decoding(Receiver<Result<Clip, String>>),
    Ready {
        voice: Arc<Voice>,
        output: Output,
        playing: bool,
    },
}

/// Plays one sound at a time.
pub struct Player {
    ctx: egui::Context,
    state: State,
    /// Position in the sound bank and name of the loaded sound.
    loaded: Option<(usize, String)>,
    volume: f32,
    looping: bool,
}

impl Player {
    pub fn new(ctx: &egui::Context, volume: f32) -> Self {
        Self {
            ctx: ctx.clone(),
            state: State::Empty,
            loaded: None,
            volume,
            looping: false,
        }
    }

    /// Decodes a sound in the background and plays it.
    pub fn play(&mut self, project: &Arc<Project>, index: usize) {
        let Some(entry) = project.sound_entries().get(index) else {
            return;
        };
        self.loaded = Some((index, entry.name.clone()));
        let (sender, receiver) = channel();
        let (project, ctx) = (Arc::clone(project), self.ctx.clone());
        thread::spawn(move || {
            let _ = sender.send(load(&project, index));
            ctx.request_repaint();
        });
        self.state = State::Decoding(receiver);
    }

    pub fn close(&mut self) {
        self.state = State::Empty;
        self.loaded = None;
    }

    /// Starts sounds that finished decoding. Returns a message when something failed.
    pub fn poll(&mut self) -> Option<String> {
        if let State::Decoding(receiver) = &self.state {
            match receiver.try_recv() {
                Ok(Ok(clip)) => self.start(clip),
                Ok(Err(error)) => return Some(self.fail(&error)),
                Err(TryRecvError::Disconnected) => {
                    return Some(self.fail("the decoder stopped unexpectedly"));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let State::Ready {
            voice,
            output,
            playing,
        } = &mut self.state
        {
            if let Some(error) = output.take_error() {
                return Some(self.fail(&error));
            }
            if *playing && voice.is_ended() {
                *playing = false;
                output.pause();
            }
            if *playing {
                self.ctx.request_repaint_after(Duration::from_millis(33));
            }
        }
        None
    }

    fn start(&mut self, clip: Clip) {
        let voice = Arc::new(Voice {
            clip,
            position: AtomicUsize::new(0),
            seek: AtomicUsize::new(NO_SEEK),
            volume: AtomicU32::new(self.volume.to_bits()),
            looping: AtomicBool::new(self.looping),
        });
        let output = Output::open(&voice, &self.ctx);
        self.state = State::Ready {
            voice,
            output,
            playing: true,
        };
    }

    fn fail(&mut self, error: &str) -> String {
        let name = self.loaded.take().map(|(_, name)| name).unwrap_or_default();
        self.state = State::Empty;
        format!("Couldn't play \"{name}\": {error}")
    }

    pub fn toggle(&mut self) {
        let State::Ready {
            voice,
            output,
            playing,
        } = &mut self.state
        else {
            return;
        };
        *playing = !*playing;
        if *playing {
            if voice.is_ended() || voice.position() >= voice.clip.len() {
                voice.seek.store(0, Ordering::Release);
            }
            output.resume();
        } else {
            output.pause();
        }
    }

    /// Moves to a fraction of the sound's length.
    pub fn seek(&mut self, fraction: f32) {
        if let State::Ready { voice, output, .. } = &mut self.state {
            let target = (voice.clip.len() as f64 * f64::from(fraction.clamp(0.0, 1.0))) as usize;
            voice.seek.store(target, Ordering::Release);
            output.flush();
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if let State::Ready { voice, .. } = &self.state {
            voice.volume.store(volume.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
        if let State::Ready { voice, .. } = &self.state {
            voice.looping.store(looping, Ordering::Relaxed);
        }
    }

    pub const fn volume(&self) -> f32 {
        self.volume
    }

    pub const fn is_looping(&self) -> bool {
        self.looping
    }

    pub const fn is_playing(&self) -> bool {
        matches!(self.state, State::Ready { playing: true, .. })
    }

    /// Position in the sound bank of the loaded sound.
    pub fn index(&self) -> Option<usize> {
        self.loaded.as_ref().map(|(index, _)| *index)
    }

    pub fn name(&self) -> Option<&str> {
        self.loaded.as_ref().map(|(_, name)| name.as_str())
    }

    pub fn clip(&self) -> Option<&Clip> {
        match &self.state {
            State::Ready { voice, .. } => Some(&voice.clip),
            _ => None,
        }
    }

    pub fn elapsed(&self) -> Duration {
        match &self.state {
            State::Ready { voice, .. } => voice.clip.time_at(voice.position()),
            _ => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

    use super::{Clip, NO_SEEK, Voice, decode_wav};

    fn voice(looping: bool) -> Voice {
        Voice {
            clip: Clip {
                channels: 2,
                rate: 100,
                samples: vec![1, -1, 2, -2, 3, -3],
                peaks: Vec::new(),
            },
            position: AtomicUsize::new(0),
            seek: AtomicUsize::new(NO_SEEK),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            looping: AtomicBool::new(looping),
        }
    }

    #[test]
    fn plays_silence_after_the_end() {
        let voice = voice(false);
        let mut out = [9; 8];
        voice.fill(&mut out);
        assert_eq!(out, [1, -1, 2, -2, 3, -3, 0, 0]);
        assert!(!voice.is_ended());
        voice.fill(&mut [9; 40]);
        assert!(voice.is_ended());
        assert_eq!(voice.position(), 3);
        // A pending seek clears endedness immediately without racing the audio thread.
        voice.seek.store(1, Ordering::Release);
        assert!(!voice.is_ended());
    }

    #[test]
    fn loops_and_seeks() {
        let voice = voice(true);
        voice.seek.store(2, Ordering::Relaxed);
        assert_eq!(voice.position(), 2);
        let mut out = [9; 6];
        voice.fill(&mut out);
        assert_eq!(out, [3, -3, 1, -1, 2, -2]);
        assert!(!voice.is_ended());
    }

    #[test]
    fn decodes_wav() {
        let mut wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(16000_u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data\x04\0\0\0\x00\x40\x00\xC0");
        let clip = decode_wav(wav).unwrap();
        assert_eq!((clip.channels, clip.rate, clip.len()), (1, 8000, 2));
        assert!((clip.peaks[1] - 0.5).abs() < 0.001);
        assert!(decode_wav(vec![0; 64]).is_err());
    }

    #[test]
    fn repairs_wav_headers() {
        // The sizes are wrong, and the format has four bytes too many.
        let mut wav = b"RIFF\x01\0\0\0WAVEfmt \x14\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(16000_u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0\0\0\0\0data\xFF\0\0\0\x00\x40\x00\xC0");
        assert!(Clip::decode(wav.clone(), usize::MAX).is_err());
        let clip = decode_wav(wav).unwrap();
        assert_eq!((clip.channels, clip.rate, clip.len()), (1, 8000, 2));
    }

    #[test]
    fn keeps_the_last_partial_adpcm_block() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x32\0\0\0\x02\0\x01\0".to_vec();
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(4096_u32.to_le_bytes());
        // 16-byte blocks of 20 samples, followed by the seven standard predictor pairs.
        wav.extend(b"\x10\0\x04\0\x20\0\x14\0\x07\0");
        for value in [
            256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232_i16,
        ] {
            wav.extend(value.to_le_bytes());
        }
        // One whole block, then the state of the next one and a single byte of nibbles.
        wav.extend(b"data\x18\0\0\0");
        wav.extend([0; 16]);
        wav.extend([0, 16, 0, 0x20, 0, 0x10, 0, 0]);
        let clip = decode_wav(wav).unwrap();
        assert_eq!(clip.len(), 20 + 4);
        // Blocks store their second sample first.
        assert_eq!(clip.samples[20..22], [0x10, 0x20]);
    }
}
