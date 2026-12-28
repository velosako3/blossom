// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PairingPayload` and `PairCode`: what one device shows and the other scans, pastes or types to pair.

use std::net::Ipv4Addr;

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use base64::engine::DecodePaddingMode;
use serde::{Deserialize, Serialize};

const LINK: &str = "blossom://pair?d=";
/// The port the words stand for.
pub const PORT: u16 = 53683;
const WORDS: usize = 8;
const CONSONANTS: &[u8; 16] = b"bdfghjklmnprstvz";
const VOWELS: &[u8; 4] = b"aeio";

const EITHER_PADDING: GeneralPurpose = GeneralPurpose::new(&URL_SAFE, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent));

/// Who a device is, where it can be reached, and a secret that is good for one pairing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Payload {
    #[serde(default = "one")]
    pub v: i32,
    pub device_id: String,
    pub device_name: String,
    /// All its addresses, to be tried in this order.
    pub hosts: Vec<String>,
    pub port: u16,
    /// 32 bytes, or 8 for words.
    pub secret: String,
}

fn one() -> i32 {
    1
}

impl Payload {
    pub fn new(device_id: &str, device_name: &str, hosts: Vec<String>, port: u16, secret: &[u8]) -> Self {
        Self { v: 1, device_id: device_id.into(), device_name: device_name.into(), hosts, port, secret: URL_SAFE_NO_PAD.encode(secret) }
    }

    pub fn link(&self) -> String {
        format!("{LINK}{}", URL_SAFE_NO_PAD.encode(serde_json::to_string(self).expect("plain data")))
    }

    pub fn secret(&self) -> Vec<u8> {
        EITHER_PADDING.decode(&self.secret).unwrap_or_default()
    }

    /// Reads a link or eight words.
    pub fn read(code: &str) -> Option<Self> {
        Self::read_link(code).or_else(|| {
            let (host, secret) = read_words(code)?;
            // Who that is comes out when it answers.
            Some(Self::new("?", &host, vec![host.clone()], PORT, &secret))
        })
    }

    fn read_link(code: &str) -> Option<Self> {
        let json = EITHER_PADDING.decode(code.trim().strip_prefix(LINK)?).ok()?;
        let read: Self = serde_json::from_slice(&json).ok()?;
        (read.v == 1 && !read.device_id.trim().is_empty() && !read.hosts.is_empty() && read.port > 0 && read.secret().len() >= 8).then_some(read)
    }
}

/// An address and a secret as eight words of two syllables, 12 bits each. 64 bits can't be guessed, and there are only
/// five tries anyway.
pub fn words(address: Ipv4Addr, secret: [u8; 8]) -> String {
    let bits = address.octets().into_iter().chain(secret).fold(0_u128, |bits, byte| bits << 8 | u128::from(byte));
    let word = |at: usize| {
        let value = (bits >> (12 * (WORDS - 1 - at))) as usize;
        [CONSONANTS[value >> 8 & 15], VOWELS[value >> 6 & 3], CONSONANTS[value >> 2 & 15], VOWELS[value & 3]].map(char::from)
    };
    (0..WORDS).map(|at| word(at).iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

fn read_words(text: &str) -> Option<(String, [u8; 8])> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '-')).filter(|word| !word.is_empty()).collect();
    let mut bits = 0_u128;
    for word in &words {
        let &[a, b, c, d] = word.as_bytes() else { return None };
        for (letter, letters, width) in [(a, &CONSONANTS[..], 4), (b, &VOWELS[..], 2), (c, &CONSONANTS[..], 4), (d, &VOWELS[..], 2)] {
            bits = bits << width | letters.iter().position(|l| *l == letter)? as u128;
        }
    }
    (words.len() == WORDS).then(|| (Ipv4Addr::from((bits >> 64) as u32).to_string(), (bits as u64).to_be_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random;

    #[test]
    fn a_link_reads_back() {
        let shown = Payload::new("desk-1", "Velo's PC ✦", vec!["192.168.1.20".into(), "10.0.0.5".into()], PORT, &random::<32>());
        let link = shown.link();
        assert!(link.starts_with("blossom://pair?d="));
        assert_eq!(Payload::read(&format!(" {link}\n")), Some(shown.clone()));
        assert_eq!((shown.secret().len(), shown.secret.len()), (32, 43));
        for nothing in ["hello", "blossom://pair?d=!!!", "blossom://pair?d=e30", "https://example.com/?d=x", ""] {
            assert_eq!(Payload::read(nothing), None, "{nothing}");
        }
        assert_eq!(Payload::read(&Payload::new("a", "a", vec!["h".into()], 1, b"short").link()), None);
    }

    #[test]
    fn eight_words_hold_an_address_and_a_secret() {
        let secret = [0, 1, 2, 3, 0xfc, 0xfd, 0xfe, 0xff];
        let code = words(Ipv4Addr::new(192, 168, 1, 20), secret);
        // 0xc0a: s (12), b→a (0), f (2), i (2); and so on.
        assert_eq!(code.split(' ').next(), Some("safi"));
        assert_eq!(code.split(' ').count(), 8);
        for typed in [code.to_uppercase(), code.replace(' ', "-"), format!("  {}\n", code.replace(' ', ",  "))] {
            let read = Payload::read(&typed).unwrap();
            assert_eq!((read.hosts[0].as_str(), read.port, read.secret().as_slice(), read.device_id.as_str()), ("192.168.1.20", PORT, &secret[..], "?"));
        }
        for nothing in ["only three words", "zzzz zzzz zzzz zzzz zzzz zzzz zzzz zzzz", &code[5..], &format!("{code} baba")] {
            assert_eq!(Payload::read(nothing), None, "{nothing}");
        }
    }
}
