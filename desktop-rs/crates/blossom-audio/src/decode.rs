// SPDX-License-Identifier: AGPL-3.0-or-later
//! Any audio symphonia can open, decoded to interleaved stereo `f32`. Opus goes to libopus.

use std::io::{Seek, SeekFrom};
use std::ptr::NonNull;

use opusic_sys as opus;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;

#[derive(Debug)]
pub enum Error {
    Media(symphonia::core::errors::Error),
    /// libopus refused a packet or its parameters.
    Opus(i32),
    /// The file has nothing playable, or a layout that isn't mono or stereo.
    Unsupported(&'static str),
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
    pcm: Vec<f32>,
}

impl Decoder {
    pub fn new(source: Box<dyn MediaSource>) -> Result<Self, Error> {
        let stream = MediaSourceStream::new(source, Default::default());
        let format = open(stream)?;
        let track = format.default_track(TrackType::Audio).ok_or(Error::Unsupported("no audio track"))?;
        let Some(CodecParameters::Audio(params)) = &track.codec_params else { return Err(Error::Unsupported("no audio track")) };
        let id = track.id;
        let (codec, rate, channels, pre_skip) = if params.codec == CODEC_ID_OPUS {
            let (channels, pre_skip) = params.extra_data.as_deref().and_then(opus_head).ok_or(Error::Unsupported("Opus channel mapping"))?;
            (Codec::Opus(Opus::new(channels)?), Opus::RATE, channels, pre_skip)
        } else {
            let rate = params.sample_rate.ok_or(Error::Unsupported("no sample rate"))?;
            let channels = params.channels.as_ref().map_or(0, |c| c.count());
            let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())?;
            (Codec::Symphonia(decoder), rate, channels, 0)
        };
        if !(1..=2).contains(&channels) {
            return Err(Error::Unsupported("more than two channels"));
        }
        Ok(Self { format: Some(format), track: id, codec, rate, channels, skip: pre_skip, pre_skip, pcm: Vec::new() })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// The next stretch of interleaved stereo samples, or `None` at the end.
    pub fn next_block(&mut self) -> Result<Option<&[f32]>, Error> {
        loop {
            let Some(format) = &mut self.format else { return Ok(None) };
            let Some(packet) = format.next_packet()? else { return Ok(None) };
            if packet.track_id != self.track {
                continue;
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
        }
        Ok(())
    }

    /// Back to the first sample. The demuxer is opened again instead of seeked: symphonia 0.6.1's WebM reader leaves
    /// its root element at the end of the file, and every seek after that fails with "not an ancestor".
    pub fn rewind(&mut self) -> Result<(), Error> {
        let Some(format) = self.format.take() else { return Err(Error::Unsupported("no stream")) };
        let mut stream = format.into_inner();
        stream.seek(SeekFrom::Start(0)).map_err(symphonia::core::errors::Error::from)?;
        self.format = Some(open(stream)?);
        match &mut self.codec {
            Codec::Symphonia(decoder) => decoder.reset(),
            Codec::Opus(decoder) => decoder.reset(),
        }
        self.skip = self.pre_skip;
        Ok(())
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
}
