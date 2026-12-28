// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PeerCrypto` and `FrameChannel`: what two devices on the local network say to each other. Both ends have to get to the
//! same bytes, so nothing here may change on its own.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::{constant_time, digest, hmac, rand};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::{Error, Result, other};

/// What comes before the point in a public key on P-256, the way Java writes it (X.509).
const P256: [u8; 26] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];

pub fn rejected(why: impl Into<String>) -> Error {
    Error::Rejected(why.into())
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand::fill(&mut bytes).expect("the system's random numbers");
    bytes
}

/// Each part after its length, so that two different lists never look the same.
fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|part| (part.len() as u32).to_be_bytes().into_iter().chain(part.iter().copied())).collect()
}

fn plain_mac(key: &[u8], message: &[u8]) -> [u8; 32] {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), message).as_ref().try_into().expect("256 bits")
}

pub fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    plain_mac(key, &joined(parts))
}

/// Whether both are the same, in a time that doesn't tell how much of them is.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    constant_time::verify_slices_are_equal(a, b).is_ok()
}

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    digest::digest(&digest::SHA256, &joined(parts)).as_ref().try_into().expect("256 bits")
}

/// HKDF with SHA-256 and one block, which is all a key takes.
pub fn hkdf(secret: &[u8], salt: &[u8], info: &str) -> [u8; 32] {
    plain_mac(&plain_mac(salt, secret), &[info.as_bytes(), &[1]].concat())
}

pub struct KeyPair {
    private: PrivateKey,
    pub public: Vec<u8>,
}

impl KeyPair {
    pub fn new() -> Self {
        let private = PrivateKey::generate(&ECDH_P256).expect("a new key");
        let point = private.compute_public_key().expect("the public half of it");
        Self { public: [&P256, point.as_ref()].concat(), private }
    }

    /// The secret both ends come to, each from its own private and the other's public key.
    pub fn agree(&self, theirs: &[u8]) -> Result<[u8; 32]> {
        let point = theirs.strip_prefix(&P256).ok_or_else(|| rejected("not a public key"))?;
        let refused = || rejected("not a public key");
        agreement::agree(&self.private, UnparsedPublicKey::new(&ECDH_P256, point), refused(), |secret| secret.try_into().map_err(|_| refused()))
    }
}

pub fn text(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// The text of `message` at `name`.
pub fn str<'a>(message: &'a Value, name: &str) -> Result<&'a str> {
    message[name].as_str().ok_or_else(|| rejected(format!("missing {name}")))
}

pub fn bytes(message: &Value, name: &str) -> Result<Vec<u8>> {
    STANDARD.decode(str(message, name)?).map_err(other)
}

/// Until the other end has proved who it is, only small messages are read: a stranger can't make this one use memory.
const STRANGER_FRAME: usize = 16 * 1024;
const MAX_FRAME: usize = 64 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(30);

/// Messages over a socket, each after its length. Once there is a key every one is encrypted with a nonce that counts up,
/// so none can be read, changed, left out or sent again.
pub struct Channel {
    socket: TcpStream,
    key: Option<LessSafeKey>,
    is_client: bool,
    sent: u64,
    received: u64,
    /// Who hasn't proved anything by then is cut off, however slowly they talk.
    deadline: Option<Instant>,
}

impl Channel {
    pub fn new(socket: TcpStream, deadline: Option<Duration>) -> Result<Self> {
        socket.set_nodelay(true)?;
        socket.set_write_timeout(Some(PATIENCE))?;
        Ok(Self { socket, key: None, is_client: true, sent: 0, received: 0, deadline: deadline.map(|time| Instant::now() + time) })
    }

    pub fn proved(&mut self) {
        self.deadline = None;
    }

    pub fn encrypt(&mut self, key: &[u8; 32], is_client: bool) {
        self.key = Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("256 bits")));
        self.is_client = is_client;
    }

    fn nonce(from_client: bool, count: u64) -> Nonce {
        let mut nonce = [0; 12];
        nonce[0] = if from_client { 1 } else { 2 };
        nonce[4..].copy_from_slice(&count.to_be_bytes());
        Nonce::assume_unique_for_key(nonce)
    }

    pub fn send(&mut self, message: &Value) -> Result<()> {
        // The length goes in front when it is known.
        let mut frame = vec![0; 4];
        serde_json::to_writer(&mut frame, message).map_err(other)?;
        if let Some(key) = &self.key {
            let tag = key.seal_in_place_separate_tag(Self::nonce(self.is_client, self.sent), Aad::empty(), &mut frame[4..]).map_err(other)?;
            frame.extend_from_slice(tag.as_ref());
            self.sent += 1;
        }
        let length = (frame.len() - 4) as u32;
        frame[..4].copy_from_slice(&length.to_be_bytes());
        Ok(self.socket.write_all(&frame)?)
    }

    fn read(&mut self, mut into: &mut [u8]) -> Result<()> {
        while !into.is_empty() {
            let left = match self.deadline {
                None => PATIENCE,
                Some(at) => at.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()).ok_or_else(|| Error::Other("too slow".into()))?.min(PATIENCE),
            };
            self.socket.set_read_timeout(Some(left))?;
            match self.socket.read(into) {
                Ok(0) => return Err(Error::Other("the connection was closed".into())),
                Ok(n) => into = &mut into[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    pub fn receive(&mut self) -> Result<Value> {
        let mut length = [0; 4];
        self.read(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        if length > if self.key.is_some() { MAX_FRAME } else { STRANGER_FRAME } {
            return Err(Error::Other("frame too large".into()));
        }
        let mut frame = vec![0; length];
        self.read(&mut frame)?;
        let message = match &self.key {
            None => &frame[..],
            Some(key) => {
                let nonce = Self::nonce(!self.is_client, self.received);
                self.received += 1;
                key.open_in_place(nonce, Aad::empty(), &mut frame).map_err(|_| rejected("a frame failed authentication"))?
            }
        };
        serde_json::from_slice(message).map_err(other)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use serde_json::json;

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn keys_come_out_as_in_the_specification() {
        // RFC 5869, test 1, but with the text the function takes. The first block of its test 3 has neither salt nor info.
        assert_eq!(hex(&plain_mac(&[0; 32], &[0x0b; 22])), "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04");
        assert_eq!(hex(&hkdf(&[0x0b; 22], &[], "")), "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d");
        assert_eq!(joined(&[b"ab", b"", b"c"]), b"\0\0\0\x02ab\0\0\0\0\0\0\0\x01c");
        assert!(same(b"ab", b"ab") && !same(b"ab", b"ac") && !same(b"ab", b"abc"));
    }

    #[test]
    fn both_ends_agree() {
        let (a, b) = (KeyPair::new(), KeyPair::new());
        assert_eq!(a.public.len(), 91);
        assert_eq!(a.agree(&b.public).unwrap(), b.agree(&a.public).unwrap());
        let mut off_the_curve = b.public.clone();
        off_the_curve[90] ^= 1;
        assert!(a.agree(&off_the_curve).is_err() && a.agree(&b.public[26..]).is_err() && a.agree(b"").is_err());
    }

    fn pair() -> (Channel, Channel) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (Channel::new(client, None).unwrap(), Channel::new(listener.accept().unwrap().0, Some(Duration::from_millis(200))).unwrap())
    }

    #[test]
    fn messages_arrive_and_forged_ones_do_not() {
        let (mut client, mut server) = pair();
        client.send(&json!({ "type": "hello" })).unwrap();
        assert_eq!(str(&server.receive().unwrap(), "type").unwrap(), "hello");
        client.send(&json!("x".repeat(STRANGER_FRAME))).unwrap();
        assert_eq!(server.receive(), Err(Error::Other("frame too large".into())));

        let (mut client, mut server) = pair();
        client.encrypt(&[7; 32], true);
        server.encrypt(&[7; 32], false);
        server.proved();
        let long = json!("ä".repeat(STRANGER_FRAME));
        for message in [&long, &json!({}), &long] {
            client.send(message).unwrap();
            assert_eq!(&server.receive().unwrap(), message);
            server.send(message).unwrap();
            assert_eq!(&client.receive().unwrap(), message);
        }
        // Something sent a second time has the wrong place in line.
        client.sent -= 1;
        client.send(&long).unwrap();
        assert_eq!(server.receive(), Err(rejected("a frame failed authentication")));
    }

    #[test]
    fn who_says_nothing_is_cut_off() {
        let (mut client, mut server) = pair();
        let started = Instant::now();
        // Talks, but not fast enough to ever say something.
        let dripping = std::thread::spawn(move || {
            for _ in 0..5 {
                _ = client.socket.write_all(&[0]);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        assert!(server.receive().is_err() && started.elapsed() < Duration::from_millis(400));
        dripping.join().unwrap();
    }
}
