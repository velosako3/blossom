// SPDX-License-Identifier: AGPL-3.0-or-later
//! Any audio symphonia can open, decoded to interleaved stereo `f32`. Opus goes to libopus.

use std::io::{Seek, SeekFrom};
use std::ptr::NonNull;

use opusic_sys as opus;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};

use crate::http::HttpStatus;

#[derive(Debug)]
pub enum Error {
    Media(symphonia::core::errors::Error),
    /// libopus refused a packet or its parameters.
    Opus(i32),
    /// The file has nothing playable, or a layout that isn't mono or stereo.
    Unsupported(&'static str),
}

impl Error {
    /// The answer of the server that ended the stream, if one did.
    pub fn http_status(&self) -> Option<u16> {
        let Error::Media(symphonia::core::errors::Error::IoError(e)) = self else { return None };
        e.get_ref()?.downcast_ref::<HttpStatus>().map(|status| status.0)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Media(e) => write!(f, "{e}"),
            Error::Opus(code) => write!(f, "libopus error {code}"),
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<symphonia::core::errors::Error> for Error {
    fn from(e: symphonia::core::errors::Error) -> Self {
        Error::Media(e)
    }
}

const PRE_ROLL_MS: i64 = 80;

enum Codec {
    Symphonia(Box<dyn AudioDecoder>),
    Opus(Opus),
}

pub struct Decoder {
    /// Empty only while [`Decoder::rewind`] swaps it.
    format: Option<Box<dyn FormatReader>>,
    track: u32,
    codec: Codec,
    rate: u32,
    channels: usize,
    /// Frames still to drop: Opus starts with a few milliseconds of encoder delay.
    skip: usize,
    pre_skip: usize,
    time_base: Option<TimeBase>,
    duration_ms: Option<i64>,
    /// Where a seek wants to go on, in milliseconds, until the first packet after it says how much to drop.
    seeking_to: Option<i64>,
    /// Where the last packet starts, in milliseconds.
    reached: Option<i64>,
    /// Neither the WebM nor the MP4 reader works again once it was at the end, so the file is opened anew.
    ended: bool,
    pcm: Vec<f32>,
}

impl Decoder {
    pub fn new(source: Box<dyn MediaSource>) -> Result<Self, Error> {
        let stream = MediaSourceStream::new(source, Default::default());
        let format = open(stream)?;
        let track = format.default_track(TrackType::Audio).ok_or(Error::Unsupported("no audio track"))?;
        let Some(CodecParameters::Audio(params)) = &track.codec_params else { return Err(Error::Unsupported("no audio track")) };
        let id = track.id;
        let time_base = track.time_base;
        // Matroska has one length for the whole file, MP4 one per track.
        let whole = format.media_info();
        let lengths = [(time_base, track.duration), (whole.time_base, whole.duration)];
        let mut lengths = lengths.into_iter().filter_map(|(base, duration)| base?.calc_duration(duration?));
        let duration_ms = lengths.next().map(|t| t.as_millis() as i64);
        let (codec, rate, channels, pre_skip) = if params.codec == CODEC_ID_OPUS {
            let (channels, pre_skip) = params.extra_data.as_deref().and_then(opus_head).ok_or(Error::Unsupported("Opus channel mapping"))?;
            (Codec::Opus(Opus::new(channels)?), Opus::RATE, channels, pre_skip)
        } else {
            let rate = params.sample_rate.ok_or(Error::Unsupported("no sample rate"))?;
            let channels = params.channels.as_ref().map_or(0, |c| c.count());
            let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())?;
            (Codec::Symphonia(decoder), rate, channels, 0)
        };
        if channels == 0 {
            return Err(Error::Unsupported("no channels"));
        }
        let format = Some(format);
        Ok(Self { format, track: id, codec, rate, channels, skip: pre_skip, pre_skip, time_base, duration_ms, seeking_to: None, reached: None, ended: false, pcm: Vec::new() })
    }

    /// Corrects a container that knows much less than there is.
    pub(crate) fn at_least(&mut self, duration_ms: Option<i64>) {
        self.duration_ms = duration_ms.filter(|ms| ms - self.duration_ms.unwrap_or(0) > 3_000).or(self.duration_ms);
    }

    /// What the container says; not every one does.
    pub fn duration_ms(&self) -> Option<i64> {
        self.duration_ms
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// The next stretch of interleaved stereo samples, or `None` at the end.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, Error> {
        loop {
            let Some(format) = &mut self.format else { return Ok(None) };
            let packet = match format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.ended = true;
                    return Ok(None);
                }
                // symphonia 0.6.1 ends an MP4 whose audio comes last with "no atom pending read".
                Err(symphonia::core::errors::Error::DecodeError(_)) if self.is_over() => {
                    self.ended = true;
                    return Ok(None);
                }
                Err(e) => return Err(e.into()),
            };
            if packet.track_id != self.track {
                continue;
            }
            self.reached = self.time_base.and_then(|base| base.calc_time(packet.pts)).map(|t| t.as_millis() as i64);
            if let Some(target) = self.seeking_to.take() {
                self.skip = ((target - self.reached.unwrap_or(target)).max(0) * i64::from(self.rate) / 1000) as usize;
            }
            self.decode(&packet)?;
            let dropped = self.skip.min(self.pcm.len() / 2);
            self.skip -= dropped;
            self.pcm.drain(..dropped * 2);
            if !self.pcm.is_empty() {
                return Ok(Some(&self.pcm));
            }
        }
    }

    fn is_over(&self) -> bool {
        self.reached.zip(self.duration_ms).is_some_and(|(at, end)| end - at < 1_000)
    }

    fn decode(&mut self, packet: &Packet) -> Result<(), Error> {
        match &mut self.codec {
            Codec::Symphonia(decoder) => decoder.decode(packet)?.copy_to_vec_interleaved(&mut self.pcm),
            Codec::Opus(decoder) => decoder.decode(&packet.data, &mut self.pcm)?,
        }
        if self.channels == 1 {
            let frames = self.pcm.len();
            self.pcm.resize(frames * 2, 0.0);
            for i in (0..frames).rev() {
                self.pcm[i * 2 + 1] = self.pcm[i];
                self.pcm[i * 2] = self.pcm[i];
            }
        } else if self.channels > 2 {
            to_stereo(&mut self.pcm, self.channels);
        }
        Ok(())
    }

    /// Back to the first sample. The demuxer is opened again instead of seeked: symphonia 0.6.1's WebM reader leaves
    /// its root element at the end of the file, and every seek after that fails with "not an ancestor".
    pub fn rewind(&mut self) -> Result<(), Error> {
        self.reopen()?;
        self.skip = self.pre_skip;
        Ok(())
    }

    /// The next block starts at `ms`. Past the end there is no next block.
    pub fn seek(&mut self, ms: i64) -> Result<(), Error> {
        if ms <= 0 {
            return self.rewind();
        }
        // Opus needs 80 ms to settle after a jump (RFC 7845, section 4.6); the other codecs a frame or two.
        let from = (ms - PRE_ROLL_MS).max(0);
        if self.ended || !self.jump(from, ms) {
            self.reopen()?;
            if !self.jump(from, ms) {
                // Nothing at or after that place, or a container that can't seek: decode up to it.
                self.reopen()?;
            }
        }
        self.reset_codec();
        self.skip = 0;
        self.reached = None;
        self.seeking_to = Some(ms);
        Ok(())
    }

    /// Whether the demuxer went to `from`, and not past `target`.
    fn jump(&mut self, from: i64, target: i64) -> bool {
        let (Some(format), Some(time)) = (&mut self.format, Time::try_from_nanos_i128(i128::from(from) * 1_000_000)) else { return false };
        let Ok(at) = format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }) else { return false };
        self.time_base.and_then(|base| base.calc_time(at.actual_ts)).is_none_or(|t| t.as_millis() as i64 <= target)
    }

    fn reopen(&mut self) -> Result<(), Error> {
        let Some(format) = self.format.take() else { return Err(Error::Unsupported("no stream")) };
        let mut stream = format.into_inner();
        stream.seek(SeekFrom::Start(0)).map_err(symphonia::core::errors::Error::from)?;
        self.format = Some(open(stream)?);
        self.reset_codec();
        self.seeking_to = None;
        self.reached = None;
        self.ended = false;
        Ok(())
    }

    fn reset_codec(&mut self) {
        match &mut self.codec {
            Codec::Symphonia(decoder) => decoder.reset(),
            Codec::Opus(decoder) => decoder.reset(),
        }
    }
}

fn open(stream: MediaSourceStream<'static>) -> Result<Box<dyn FormatReader>, Error> {
    Ok(symphonia::default::get_probe().probe(&Hint::new(), stream, FormatOptions::default(), MetadataOptions::default())?)
}

/// Channel count and pre-skip from an `OpusHead`, for the mono and stereo mapping (family 0, RFC 7845 section 5.1).
fn opus_head(head: &[u8]) -> Option<(usize, usize)> {
    if head.len() < 19 || !head.starts_with(b"OpusHead") || head[18] != 0 || !(1..=2).contains(&head[9]) {
        return None;
    }
    Some((head[9] as usize, u16::from_le_bytes([head[10], head[11]]) as usize))
}

struct Opus {
    state: NonNull<opus::OpusDecoder>,
    channels: usize,
}

// SAFETY: a decoder has no ties to the thread that made it, and every call goes through `&mut self`.
unsafe impl Send for Opus {}

impl Opus {
    const RATE: u32 = 48_000;
    /// 120 ms, the longest packet there is.
    const MAX_FRAMES: usize = 5_760;

    fn new(channels: usize) -> Result<Self, Error> {
        let mut error = 0;
        // SAFETY: plain values in, and `error` outlives the call.
        let state = unsafe { opus::opus_decoder_create(Self::RATE as i32, channels as i32, &mut error) };
        NonNull::new(state).filter(|_| error == 0).map(|state| Self { state, channels }).ok_or(Error::Opus(error))
    }

    fn decode(&mut self, packet: &[u8], pcm: &mut Vec<f32>) -> Result<(), Error> {
        pcm.resize(Self::MAX_FRAMES * self.channels, 0.0);
        // SAFETY: `packet` is readable for its length and `pcm` holds MAX_FRAMES frames of `channels` samples.
        let frames = unsafe {
            opus::opus_decode_float(self.state.as_ptr(), packet.as_ptr(), packet.len() as i32, pcm.as_mut_ptr(), Self::MAX_FRAMES as i32, 0)
        };
        if frames < 0 {
            pcm.clear();
            return Err(Error::Opus(frames));
        }
        pcm.truncate(frames as usize * self.channels);
        Ok(())
    }

    fn reset(&mut self) {
        // SAFETY: OPUS_RESET_STATE takes no argument.
        unsafe { opus::opus_decoder_ctl(self.state.as_ptr(), opus::OPUS_RESET_STATE) };
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        // SAFETY: made by opus_decoder_create and freed once.
        unsafe { opus::opus_decoder_destroy(self.state.as_ptr()) }
    }
}

/// Mixes surround sound down in place: the centre to both sides and what is behind to its side, 3 dB quieter, and without
/// the bass channel, like everyone does. Channels come in the order of WAVE files.
fn to_stereo(pcm: &mut Vec<f32>, channels: usize) {
    const LESS: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let frames = pcm.len() / channels;
    // The share of each channel on the left and on the right.
    let shares = |channel| match (channels, channel) {
        (_, 0) => (1.0, 0.0),
        (_, 1) => (0.0, 1.0),
        (4, 2) => (LESS, 0.0),
        (4, 3) => (0.0, LESS),
        (_, 2) => (LESS, LESS),
        (6.., 3) => (0.0, 0.0),
        (6.., n) if n % 2 == 0 => (LESS, 0.0),
        (5, 3) => (LESS, 0.0),
        _ => (0.0, LESS),
    };
    let shares: Vec<(f32, f32)> = (0..channels).map(shares).collect();
    let loudest = shares.iter().map(|(left, _)| left).sum::<f32>();
    for frame in 0..frames {
        let (mut left, mut right) = (0.0, 0.0);
        for (channel, (to_left, to_right)) in shares.iter().enumerate() {
            let sample = pcm[frame * channels + channel];
            left += sample * to_left;
            right += sample * to_right;
        }
        (pcm[frame * 2], pcm[frame * 2 + 1]) = (left / loudest, right / loudest);
    }
    pcm.truncate(frames * 2);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// One second of 440 Hz, stereo, peaking at -15.0 dBFS (0.178) by `ffmpeg volumedetect`: `ffmpeg -f lavfi -i sine=440:d=1:r=48000 -af volume=2 -ac 2 -b:a 96k`.
    const TONE: &[u8] = include_bytes!("../tests/data/tone.webm");

    fn decode_all(decoder: &mut Decoder) -> Vec<f32> {
        let mut all = Vec::new();
        while let Some(pcm) = decoder.next_block().unwrap() {
            all.extend_from_slice(pcm);
        }
        all
    }

    #[test]
    fn surround_sound_keeps_its_sides() {
        let mix = |channels: usize, loud: usize| {
            let mut pcm = vec![0.0; channels * 2];
            pcm[channels + loud] = 1.0;
            to_stereo(&mut pcm, channels);
            assert_eq!((pcm.len(), pcm[0], pcm[1]), (4, 0.0, 0.0));
            (pcm[2] > 0.1, pcm[3] > 0.1)
        };
        assert_eq!((0..6).map(|i| mix(6, i)).collect::<Vec<_>>(), [(true, false), (false, true), (true, true), (false, false), (true, false), (false, true)]);
        assert_eq!((mix(5, 3), mix(5, 4), mix(4, 2), mix(4, 3), mix(3, 2)), ((true, false), (false, true), (true, false), (false, true), (true, true)));
        let mut full = vec![1.0; 6];
        to_stereo(&mut full, 6);
        assert!((full[0] - 1.0).abs() < 1e-6 && (full[1] - 1.0).abs() < 1e-6, "never louder than full");
    }

    #[test]
    fn opus_in_webm_keeps_pitch_level_and_length() {
        let mut decoder = Decoder::new(Box::new(Cursor::new(TONE))).unwrap();
        assert_eq!(decoder.sample_rate(), 48_000);
        let all = decode_all(&mut decoder);
        let frames = all.len() / 2;
        assert!((48_000..=48_960).contains(&frames), "{frames} frames");
        let middle: Vec<f32> = all[9_600 * 2..38_400 * 2].iter().step_by(2).copied().collect();
        let crossings = middle.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((263..=265).contains(&crossings), "440 Hz for 0.6 s: {crossings}");
        let peak = middle.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((0.17..0.19).contains(&peak), "peak {peak}");

        decoder.rewind().unwrap();
        assert_eq!(decode_all(&mut decoder), all, "a second pass decodes the same samples");
    }

    /// 12 seconds of 440 Hz whose loudness grows evenly from nothing: `volume=2,volume='t/12':eval=frame`. The index
    /// for seeking is at the end of the first file and at the front of the second, as YouTube has it.
    const RAMPS: [&[u8]; 3] = [include_bytes!("../tests/data/ramp0.webm"), include_bytes!("../tests/data/ramp1.webm"), include_bytes!("../tests/data/ramp.m4a")];

    /// Seconds into a ramp, by the loudness of the next 100 ms.
    fn place(decoder: &mut Decoder) -> f32 {
        let wanted = decoder.sample_rate() as usize / 10 * 2;
        let mut pcm = Vec::new();
        while pcm.len() < wanted {
            pcm.extend_from_slice(decoder.next_block().unwrap().expect("more audio"));
        }
        let power = pcm[..wanted].iter().map(|v| v * v).sum::<f32>() / wanted as f32;
        // A full-scale sine of the source is 0.177 high, and its mean square is half of that squared.
        (power * 2.0).sqrt() / 0.1768 * 12.0 - 0.05
    }

    #[test]
    fn seeking_lands_where_it_says() {
        for (i, ramp) in RAMPS.into_iter().enumerate() {
            let mut decoder = Decoder::new(Box::new(Cursor::new(ramp))).unwrap();
            let length = decoder.duration_ms().unwrap();
            assert!((11_990..12_100).contains(&length), "file {i}: {length} ms");
            for ms in [3_000, 9_500, 1_250, 11_000, 0, 6_000] {
                decoder.seek(ms).unwrap();
                let at = place(&mut decoder);
                assert!((at - ms as f32 / 1000.0).abs() < 0.15, "file {i}: {ms} ms gave {at} s");
            }
            // Every sample from there to the end, and again after having reached it.
            for _ in 0..2 {
                decoder.seek(10_000).unwrap();
                let frames = decode_all(&mut decoder).len() as i64 / 2;
                let left = frames * 1000 / i64::from(decoder.sample_rate());
                assert!((left - 2_000).abs() < 60, "file {i}: {left} ms left");
            }
            decoder.seek(20_000).unwrap();
            assert!(decoder.next_block().unwrap().is_none(), "file {i}");
        }
    }
}
