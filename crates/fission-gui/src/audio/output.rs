// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sends a [`Voice`] to the system's audio device.

#[cfg(all(unix, not(target_os = "macos")))]
pub use pulse::Output;

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub use device::Output;

#[cfg(all(unix, not(target_os = "macos")))]
mod pulse {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;

    use eframe::egui;
    use futures_executor::block_on;
    use pulseaudio::{AsPlaybackSource, Client, ClientError, PlaybackStream, protocol};

    use super::super::Voice;

    /// Length of audio buffered by the server. Short, so the position shown stays accurate.
    const LATENCY_MS: u32 = 60;

    type ErrorSlot = Arc<Mutex<Option<String>>>;

    enum Request {
        Pause,
        Resume,
        Flush,
    }

    /// A `PulseAudio` or `PipeWire` stream, closed when dropped.
    pub struct Output {
        requests: Sender<Request>,
        errors: ErrorSlot,
    }

    impl Output {
        pub fn open(voice: &Arc<Voice>, ctx: &egui::Context) -> Self {
            let (requests, receiver) = channel();
            let errors = ErrorSlot::default();
            let (voice, slot, ctx) = (Arc::clone(voice), Arc::clone(&errors), ctx.clone());
            thread::spawn(move || {
                if let Err(error) = run(voice, &receiver) {
                    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
                    ctx.request_repaint();
                }
            });
            Self { requests, errors }
        }

        pub fn take_error(&mut self) -> Option<String> {
            self.errors
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
        }

        pub fn pause(&self) {
            let _ = self.requests.send(Request::Pause);
        }

        pub fn resume(&self) {
            let _ = self.requests.send(Request::Resume);
        }

        /// Drops buffered audio after a seek.
        pub fn flush(&self) {
            let _ = self.requests.send(Request::Flush);
        }
    }

    /// Serves requests until the [`Output`] is dropped.
    fn run(voice: Arc<Voice>, requests: &Receiver<Request>) -> Result<(), ClientError> {
        let client = Client::from_env(c"Fission")?;
        let stream = open_stream(&client, voice)?;
        for request in requests {
            block_on(async {
                match request {
                    Request::Pause => stream.cork().await,
                    Request::Resume => stream.uncork().await,
                    Request::Flush => stream.flush().await,
                }
            })?;
        }
        block_on(stream.delete())
    }

    fn open_stream(client: &Client, voice: Arc<Voice>) -> Result<PlaybackStream, ClientError> {
        let channels = voice.channels().get();
        let bytes_per_ms = (voice.clip.rate * u32::from(channels) * 2 / 1000).max(1);
        let params = protocol::PlaybackStreamParams {
            sample_spec: protocol::SampleSpec {
                format: protocol::SampleFormat::S16Le,
                channels: channels as u8,
                sample_rate: voice.clip.rate,
            },
            channel_map: if channels == 1 {
                protocol::ChannelMap::mono()
            } else {
                protocol::ChannelMap::stereo()
            },
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: protocol::stream::BufferAttr {
                target_length: bytes_per_ms * LATENCY_MS,
                ..Default::default()
            },
            flags: protocol::stream::StreamFlags {
                adjust_latency: true,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut samples = Vec::new();
        let source = move |out: &mut [u8]| {
            samples.resize(out.len() / 2, 0);
            voice.fill(&mut samples);
            for (bytes, sample) in out.as_chunks_mut::<2>().0.iter_mut().zip(&samples) {
                *bytes = sample.to_le_bytes();
            }
            // Never zero, which would end the stream and make replaying impossible.
            samples.len() * 2
        };
        block_on(client.create_playback_stream(params, source.as_playback_source()))
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod device {
    use std::sync::Arc;
    use std::time::Duration;

    use eframe::egui;
    use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};

    use super::super::Voice;

    /// A stream on the default audio device, closed when dropped.
    pub struct Output {
        // Dropping the device stops playback, so it lives next to the player that uses it.
        stream: Option<Box<(MixerDeviceSink, Player)>>,
        error: Option<String>,
    }

    impl Output {
        pub fn open(voice: &Arc<Voice>, _ctx: &egui::Context) -> Self {
            let mut error = None;
            let stream = match DeviceSinkBuilder::open_default_sink() {
                Ok(device) => {
                    let player = Player::connect_new(device.mixer());
                    player.append(VoiceSource {
                        voice: Arc::clone(voice),
                        block: Vec::new().into_iter(),
                    });
                    Some(Box::new((device, player)))
                }
                Err(err) => {
                    error = Some(err.to_string());
                    None
                }
            };
            Self { stream, error }
        }

        pub const fn take_error(&mut self) -> Option<String> {
            self.error.take()
        }

        pub fn pause(&self) {
            if let Some((_, player)) = self.stream.as_deref() {
                player.pause();
            }
        }

        pub fn resume(&self) {
            if let Some((_, player)) = self.stream.as_deref() {
                player.play();
            }
        }

        /// The source reads the new position by itself within a few milliseconds.
        #[allow(clippy::unused_self)]
        pub const fn flush(&self) {}
    }

    /// Reads the voice in small blocks, so seeking and volume changes are heard at once.
    struct VoiceSource {
        voice: Arc<Voice>,
        block: std::vec::IntoIter<i16>,
    }

    impl Iterator for VoiceSource {
        type Item = f32;

        fn next(&mut self) -> Option<f32> {
            const BLOCK: usize = 512;
            if self.block.len() == 0 {
                let mut samples = vec![0; BLOCK];
                self.voice.fill(&mut samples);
                self.block = samples.into_iter();
            }
            self.block.next().map(|s| f32::from(s) / 32768.0)
        }
    }

    impl Source for VoiceSource {
        fn current_span_len(&self) -> Option<usize> {
            None
        }

        fn channels(&self) -> rodio::ChannelCount {
            self.voice.channels()
        }

        fn sample_rate(&self) -> rodio::SampleRate {
            rodio::SampleRate::new(self.voice.clip.rate).unwrap_or(rodio::SampleRate::MIN)
        }

        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }
}
