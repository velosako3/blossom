// SPDX-License-Identifier: LGPL-2.1-or-later
//! Ported from VLC 3.0.20's modules/audio_filter/equalizer.c, Copyright (C) 2004-2012 VLC authors and VideoLAN,
//! author Laurent Aimar.
//! Modified for blossom, 2026: in Rust, stereo, one pass, settings without a lock.
//!
//! The Kotlin app plays through libVLC, so this is the equalizer its users know. As there, it plays a quarter as loud
//! when it is on: room for the bands that are turned up.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Where the bands are, in Hz: `f_iso_frequency_table_10b`.
const BANDS: [f32; 10] = [31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
const IN_FACTOR: f32 = 0.25;

/// The sound the user chose. Every voice reads the same one while it plays.
#[derive(Default)]
pub struct Equalizer {
    on: AtomicU32,
    /// Bits of the `f32`s: the preamp's factor and what each band adds.
    preamp: AtomicU32,
    bands: [AtomicU32; 10],
}

impl Equalizer {
    /// In decibels; `None` turns it off.
    pub fn set(&self, sound: Option<(f32, [f32; 10])>) {
        if let Some((preamp, bands)) = sound {
            self.preamp.store(10f32.powf(preamp.clamp(-20.0, 20.0) / 20.0).to_bits(), Relaxed);
            for (to, db) in self.bands.iter().zip(bands) {
                to.store((IN_FACTOR * (10f32.powf(db.clamp(-20.0, 20.0) / 20.0) - 1.0)).to_bits(), Relaxed);
            }
        }
        self.on.store(sound.is_some().into(), Relaxed);
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    alpha: f32,
    beta: f32,
    gamma: f32,
    /// The last two results of each channel.
    y: [[f32; 2]; 2],
}

impl Band {
    fn new(frequency: f32, rate: f32) -> Self {
        // Nothing can be done beyond half the rate.
        if frequency > rate * 0.5 {
            return Self::default();
        }
        // An octave wide.
        let octave = 2f32.powf(0.5);
        let theta_1 = 2.0 * std::f32::consts::PI * frequency / rate;
        let theta_2 = theta_1 / octave;
        let sin = theta_2.sin();
        let product = (theta_2 * 0.5 * (octave + 1.0)).sin() * (theta_2 * 0.5 * (octave - 1.0)).sin();
        let half = sin * 0.5;
        let den = half + product;
        Self { alpha: product / den, beta: (half - product) / den, gamma: sin * theta_1.cos() / den, y: [[0.0; 2]; 2] }
    }
}

/// One voice's filters.
pub struct Filters {
    bands: [Band; 10],
    /// The last two samples of each channel.
    x: [[f32; 2]; 2],
    was_on: bool,
}

impl Filters {
    pub fn new(rate: u32) -> Self {
        Self { bands: BANDS.map(|f| Band::new(f, rate as f32)), x: [[0.0; 2]; 2], was_on: false }
    }

    pub fn run(&mut self, sound: &Equalizer, frames: &mut [f32]) {
        let on = sound.on.load(Relaxed) != 0;
        if on && !self.was_on {
            self.x = Default::default();
            self.bands.iter_mut().for_each(|band| band.y = Default::default());
        }
        self.was_on = on;
        if !on {
            return;
        }
        let load = |bits: &AtomicU32| f32::from_bits(bits.load(Relaxed));
        let (preamp, amps) = (load(&sound.preamp), sound.bands.each_ref().map(load));
        for frame in frames.as_chunks_mut::<2>().0 {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let (x, before) = (*sample, &mut self.x[channel]);
                let mut sum = 0.0;
                for (band, amp) in self.bands.iter_mut().zip(amps) {
                    let y = &mut band.y[channel];
                    let new = band.alpha * (x - before[1]) + band.gamma * y[0] - band.beta * y[1];
                    // Numbers too small to hear are slow to work with.
                    *y = [if new.abs() < 1e-20 { 0.0 } else { new }, y[0]];
                    sum += new * amp;
                }
                *before = [x, before[0]];
                *sample = preamp * (IN_FACTOR * x + sum);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much louder a tone gets, in decibels.
    fn change(frequency: f32, preamp: f32, bands: [f32; 10]) -> f32 {
        let sound = Equalizer::default();
        sound.set(Some((preamp, bands)));
        let tone = |i: usize| (i as f32 * frequency * std::f32::consts::TAU / 48_000.0).sin() * 0.1;
        let mut samples: Vec<f32> = (0..96_000).flat_map(|i| [tone(i), -tone(i)]).collect();
        let before = samples.clone();
        Filters::new(48_000).run(&sound, &mut samples);
        assert!(samples.as_chunks::<2>().0.iter().all(|[l, r]| l == &-r), "both channels alike");
        let power = |s: &[f32]| s[96_000..].iter().map(|v| v * v).sum::<f32>();
        10.0 * (power(&samples) / power(&before)).log10()
    }

    #[test]
    fn a_band_lifts_its_frequency_by_what_it_says() {
        for (i, frequency) in BANDS.into_iter().enumerate().take(9) {
            let mut bands = [0.0; 10];
            bands[i] = 6.0;
            let up = change(frequency, 0.0, bands) + 12.04;
            assert!((up - 6.0).abs() < 0.15, "{frequency} Hz: {up}");
            let far = BANDS[(i + 5) % 10];
            let elsewhere = change(far, 0.0, bands) + 12.04;
            assert!(elsewhere.abs() < 0.3, "{far} Hz: {elsewhere}");
        }
    }

    #[test]
    fn twelve_decibels_of_preamp_are_what_it_was() {
        assert!(change(440.0, 12.04, [0.0; 10]).abs() < 0.01);
        assert!((change(440.0, 0.0, [0.0; 10]) + 12.04).abs() < 0.01);
        let mut samples = [0.5, -0.25];
        Filters::new(48_000).run(&Equalizer::default(), &mut samples);
        assert_eq!(samples, [0.5, -0.25], "off, it does nothing");
    }
}
