// SPDX-License-Identifier: AGPL-3.0-or-later
//! One stream, decoded on its own thread into a ring buffer that the device callback empties.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::decode::{Decoder, Error};

/// How far decoding runs ahead of the device.
const AHEAD_MS: usize = 500;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    started: AtomicBool,
    frames: AtomicU64,
    underruns: AtomicU64,
    device_underruns: AtomicU64,
    device_errors: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames the device has taken from the stream.
    pub frames: u64,
    /// Callbacks that found less audio than they needed after playback began.
    pub underruns: u64,
    /// Times the device itself ran dry because the audio thread was scheduled too late: an audible gap.
    pub device_underruns: u64,
    pub device_errors: u64,
}

pub struct Player {
    shared: Arc<Shared>,
    decoding: Option<JoinHandle<()>>,
    _stream: cpal::Stream,
}

impl Player {
    /// Plays `decoder` on the default device, over and over.
    pub fn repeat(decoder: Decoder) -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host().default_output_device().ok_or("no audio output device")?;
        let rate = decoder.sample_rate();
        let shared = Arc::new(Shared::default());
        let (producer, consumer) = RingBuffer::new(rate as usize * 2 * AHEAD_MS / 1000);
        let config = StreamConfig { channels: 2, sample_rate: rate, buffer_size: BufferSize::Default };
        let errors = shared.clone();
        let on_error = move |e: cpal::Error| {
            let counter = if e.kind() == cpal::ErrorKind::Xrun { &errors.device_underruns } else { &errors.device_errors };
            counter.fetch_add(1, Ordering::Relaxed);
        };
        let stream = device.build_output_stream(config, fill(consumer, shared.clone()), on_error, None)?;
        let state = shared.clone();
        let decoding = std::thread::Builder::new().name("audio-decode".into()).stack_size(512 * 1024).spawn(move || feed(decoder, producer, &state))?;
        stream.play()?;
        Ok(Self { shared, decoding: Some(decoding), _stream: stream })
    }

    pub fn stats(&self) -> Stats {
        Stats {
            frames: self.shared.frames.load(Ordering::Relaxed),
            underruns: self.shared.underruns.load(Ordering::Relaxed),
            device_underruns: self.shared.device_underruns.load(Ordering::Relaxed),
            device_errors: self.shared.device_errors.load(Ordering::Relaxed),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.decoding.take() {
            let _ = thread.join();
        }
    }
}

/// The device callback: no locks, no allocation, silence when the ring is empty.
fn fill(mut ring: Consumer<f32>, shared: Arc<Shared>) -> impl FnMut(&mut [f32], &cpal::OutputCallbackInfo) + Send + 'static {
    move |out, _| {
        let wanted = out.len();
        let (filled, rest) = ring.pop_partial_slice(out);
        let got = filled.len();
        rest.fill(0.0);
        if got > 0 {
            shared.started.store(true, Ordering::Relaxed);
        }
        if got < wanted && shared.started.load(Ordering::Relaxed) {
            shared.underruns.fetch_add(1, Ordering::Relaxed);
        }
        shared.frames.fetch_add(got as u64 / 2, Ordering::Relaxed);
    }
}

fn feed(mut decoder: Decoder, mut ring: Producer<f32>, shared: &Shared) {
    while !shared.stop.load(Ordering::Relaxed) {
        let pcm = match decoder.next_block() {
            Ok(Some(pcm)) => pcm,
            Ok(None) => match decoder.rewind() {
                Ok(()) => continue,
                Err(e) => return report(&e),
            },
            Err(e) => return report(&e),
        };
        let mut left = pcm;
        while !left.is_empty() && !shared.stop.load(Ordering::Relaxed) {
            left = ring.push_partial_slice(left).1;
            if !left.is_empty() {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

fn report(error: &Error) {
    eprintln!("audio stopped: {error}");
}
