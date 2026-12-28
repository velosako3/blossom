// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PeerSync`, `PeerServer` and `PeerClient`: two devices on the same network find out what the other lacks and hand it
//! over, also what they have from third ones. So changes get around between devices that never meet.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use blossom_library::Opener;
use blossom_library::op::now_ms;
use blossom_store::Secrets;
use serde_json::{Value, json};
use socket2::{Domain, Socket, Type};

use crate::controller::Heard;
use crate::crypto::{Channel, KeyPair, bytes, hkdf, mac, random, rejected, same, sha256, str, text};
use crate::pairing::Payload;
use crate::{Error, Result, codec, other};

/// What both ends share: the devices that are trusted and the library.
pub struct Peers {
    pub library: Opener,
    pub secrets: Arc<Secrets>,
    pub id: String,
    pub name: Mutex<String>,
    /// Where each paired device was last reached. That changes, so it is never stored.
    pub addresses: Mutex<HashMap<String, (String, u16)>>,
    /// Where this device can be reached, or 0. The others are told, so that they can start too.
    pub port: AtomicU16,
    pub heard: Box<dyn Fn(Heard) + Send + Sync>,
}

/// The device that was paired with.
#[derive(Debug, PartialEq)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
}

fn key_name(peer: &str) -> String {
    format!("peer.{peer}")
}

impl Peers {
    pub fn key(&self, peer: &str) -> Option<Vec<u8>> {
        STANDARD.decode(self.secrets.get(&key_name(peer))?).ok()
    }

    fn trust(&self, peer: &str, name: &str, key: &[u8; 32]) -> Result<()> {
        self.secrets.put(&key_name(peer), &text(key))?;
        let fingerprint: String = sha256(&[key]).iter().map(|byte| format!("{byte:02x}")).collect();
        self.library.open()?.trust(peer, name, &fingerprint, now_ms())?;
        (self.heard)(Heard::Paired(name.into()));
        Ok(())
    }

    /// What it sent stays in the library.
    pub fn forget(&self, peer: &str) -> Result<()> {
        self.secrets.remove(&key_name(peer))?;
        self.addresses.lock().unwrap().remove(peer);
        Ok(self.library.open()?.forget(peer)?)
    }

    pub fn know_address(&self, peer: &str, host: &str, port: u16) {
        self.addresses.lock().unwrap().insert(peer.into(), (host.into(), port));
    }

    /// The last operation this side has of every device.
    fn known(&self) -> Result<HashMap<String, i64>> {
        Ok(self.library.open()?.known_devices()?)
    }

    /// The operations this side has and the other lacks, one on each line.
    fn newer_than(&self, theirs: &Value) -> Result<String> {
        let library = self.library.open()?;
        let mut lines = String::new();
        for (device, last) in library.known_devices()? {
            let after = theirs[&device].as_i64().unwrap_or(0);
            if last > after {
                library.operations_since(&device, after)?.iter().for_each(|op| lines += &(codec::encode(op) + "\n"));
            }
        }
        Ok(lines)
    }

    fn receive(&self, lines: &str) -> Result<usize> {
        let new = self.library.open()?.receive(codec::known(lines))?;
        if new > 0 {
            (self.heard)(Heard::News);
        }
        Ok(new)
    }

    fn name(&self) -> String {
        self.name.lock().unwrap().clone()
    }

    // Starting

    fn connect(host: &str, port: u16) -> Result<Channel> {
        let address = (host, port).to_socket_addrs()?.next().ok_or_else(|| Error::Other(format!("no address for {host}")))?;
        Channel::new(TcpStream::connect_timeout(&address, Duration::from_secs(3))?, None)
    }

    /// Pairs with the device that shows `code`.
    pub fn pair(&self, code: &Payload) -> Result<Paired> {
        let reached = code.hosts.iter().find_map(|host| Some((host, Self::connect(host, code.port).ok()?)));
        let (host, mut channel) = reached.ok_or_else(|| Error::Other(format!("can't reach {}", code.device_name)))?;
        let (secret, mine) = (code.secret(), KeyPair::new());
        channel.send(&json!({ "type": "pair", "deviceId": self.id, "deviceName": self.name(), "pub": text(&mine.public), "port": self.port.load(Relaxed) }))?;
        let reply = channel.receive()?;
        if reply["type"] != "pair" {
            return Err(rejected("the other device isn't waiting to pair"));
        }
        let (id, name, theirs) = (str(&reply, "deviceId")?, str(&reply, "deviceName")?, bytes(&reply, "pub")?);
        let transcript = sha256(&[self.id.as_bytes(), &mine.public, id.as_bytes(), &theirs]);
        // This side proves first that it knows the secret. The other one answers with a proof only if that was right.
        channel.send(&json!({ "mac": text(&mac(&secret, &[b"C", &transcript])) }))?;
        let done = channel.receive()?;
        if done["type"] != "ok" {
            return Err(rejected("wrong pairing code"));
        }
        if !same(&bytes(&done, "mac")?, &mac(&secret, &[b"S", &transcript])) {
            return Err(rejected("the other device couldn't prove the code"));
        }
        self.trust(id, name, &hkdf(&mine.agree(&theirs)?, &transcript, "blossom-peer-key"))?;
        self.know_address(id, host, code.port);
        Ok(Paired { id: id.into(), name: name.into(), host: host.clone(), port: code.port })
    }

    /// Exchanges what is new with a paired device. Returns how much came in.
    pub fn sync(&self, host: &str, port: u16, peer: &str) -> Result<usize> {
        let key = self.key(peer).ok_or_else(|| rejected(format!("{peer} isn't paired")))?;
        let mut channel = Self::connect(host, port)?;
        let nonce = random::<32>();
        channel.send(&json!({ "type": "hello", "deviceId": self.id, "nonce": text(&nonce), "port": self.port.load(Relaxed) }))?;
        let reply = channel.receive()?;
        if reply["type"] != "hello" || str(&reply, "deviceId")? != peer {
            return Err(rejected(format!("{peer} refused")));
        }
        let theirs = bytes(&reply, "nonce")?;
        // Only the device itself has the key, whoever answers here.
        if !same(&bytes(&reply, "mac")?, &mac(&key, &[b"S", &nonce, &theirs, self.id.as_bytes(), peer.as_bytes()])) {
            return Err(rejected(format!("this isn't {peer}")));
        }
        channel.send(&json!({ "mac": text(&mac(&key, &[b"C", &theirs, &nonce, peer.as_bytes(), self.id.as_bytes()])) }))?;
        channel.encrypt(&hkdf(&key, &[&nonce, theirs.as_slice()].concat(), "blossom-session"), true);
        channel.send(&json!({ "known": self.known()? }))?;
        let answer = channel.receive()?;
        let pulled = self.receive(str(&answer, "ops")?)?;
        channel.send(&json!({ "ops": self.newer_than(&answer["known"])? }))?;
        if channel.receive()?["type"] != "done" {
            return Err(Error::Other(format!("{peer} didn't confirm")));
        }
        self.library.open()?.saw(peer, now_ms())?;
        self.know_address(peer, host, port);
        Ok(pulled)
    }
}

/// So many connections are looked after at once. Further ones are turned away.
const MAX_AT_ONCE: usize = 8;

/// The time in which one other device can pair.
struct Window {
    /// Of the QR code and of the words.
    secrets: Vec<Vec<u8>>,
    tries: u32,
    number: u64,
}

/// Answers paired devices and, while a window is open, one that isn't paired yet. Strangers get little: small messages,
/// a short time to prove who they are, and nothing that was made with a secret before they have shown that they know it.
pub struct Server {
    peers: Arc<Peers>,
    pub port: u16,
    window: Mutex<Option<Window>>,
    windows: Mutex<u64>,
    busy: AtomicUsize,
    patience: Duration,
}

/// Listens on every address of this computer.
fn listen(port: u16) -> Result<TcpListener> {
    let on = |domain, address: IpAddr| -> std::io::Result<TcpListener> {
        let socket = Socket::new(domain, Type::STREAM, None)?;
        if domain == Domain::IPV6 {
            // Windows takes only one kind of address otherwise.
            socket.set_only_v6(false)?;
        }
        // Elsewhere this lets others listen on the same port.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::new(address, port).into())?;
        socket.listen(16)?;
        Ok(socket.into())
    };
    match on(Domain::IPV6, Ipv6Addr::UNSPECIFIED.into()) {
        // Windows would give the port away again for IPv4 alone, and then nothing would arrive here.
        Err(e) if e.kind() != std::io::ErrorKind::AddrInUse => Ok(on(Domain::IPV4, Ipv4Addr::UNSPECIFIED.into())?),
        socket => Ok(socket?),
    }
}

impl Server {
    pub fn start(peers: Arc<Peers>, port: u16, patience: Duration) -> Result<Arc<Self>> {
        let listener = listen(port)?;
        let port = listener.local_addr()?.port();
        peers.port.store(port, Relaxed);
        let server = Arc::new(Self { peers, port, window: Mutex::default(), windows: Mutex::default(), busy: AtomicUsize::new(0), patience });
        let accepting = server.clone();
        let accept = move || {
            for socket in listener.incoming() {
                let Ok(socket) = socket else {
                    // Out of sockets, for example. That is no reason to keep the processor busy.
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                };
                if accepting.busy.fetch_add(1, Relaxed) >= MAX_AT_ONCE {
                    accepting.busy.fetch_sub(1, Relaxed);
                    continue;
                }
                let server = accepting.clone();
                let answer = move || {
                    _ = server.answer(socket);
                    server.busy.fetch_sub(1, Relaxed);
                };
                if std::thread::Builder::new().name("peer".into()).spawn(answer).is_err() {
                    accepting.busy.fetch_sub(1, Relaxed);
                }
            }
        };
        std::thread::Builder::new().name("peers".into()).stack_size(128 * 1024).spawn(accept)?;
        Ok(server)
    }

    /// Lets one device pair that knows any of the secrets.
    pub fn open_window(&self, secrets: Vec<Vec<u8>>) {
        let mut number = self.windows.lock().unwrap();
        *number += 1;
        *self.window.lock().unwrap() = Some(Window { secrets, tries: 5, number: *number });
    }

    pub fn close_window(&self) {
        *self.window.lock().unwrap() = None;
    }

    fn answer(&self, socket: TcpStream) -> Result<()> {
        let host = socket.peer_addr()?.ip().to_canonical().to_string();
        let mut channel = Channel::new(socket, Some(self.patience))?;
        let hello = channel.receive()?;
        let good = match hello["type"].as_str() {
            Some("pair") => self.pair(&mut channel, &hello)?,
            Some("hello") => self.session(&mut channel, &hello)?,
            _ => false,
        };
        if good && let Some(port) = hello["port"].as_u64().and_then(|port| u16::try_from(port).ok()).filter(|port| *port > 0) {
            self.peers.know_address(str(&hello, "deviceId")?, &host, port);
        }
        Ok(())
    }

    fn pair(&self, channel: &mut Channel, hello: &Value) -> Result<bool> {
        let refuse = json!({ "type": "reject" });
        // Every try counts, also one that is given up halfway.
        let open = self.window.lock().unwrap().as_mut().filter(|window| window.tries > 0).map(|window| {
            window.tries -= 1;
            (window.secrets.clone(), window.number)
        });
        let Some((secrets, number)) = open else {
            channel.send(&refuse)?;
            return Ok(false);
        };
        let (id, name, theirs) = (str(hello, "deviceId")?, str(hello, "deviceName")?, bytes(hello, "pub")?);
        let mine = KeyPair::new();
        let transcript = sha256(&[id.as_bytes(), &theirs, self.peers.id.as_bytes(), &mine.public]);
        channel.send(&json!({ "type": "pair", "deviceId": self.peers.id, "deviceName": self.peers.name(), "pub": text(&mine.public) }))?;
        let proof = bytes(&channel.receive()?, "mac")?;
        let secret = secrets.iter().find(|secret| same(&proof, &mac(secret, &[b"C", &transcript])));
        // It is used up by whoever comes first, if it wasn't closed in the meantime.
        let won = secret.filter(|_| self.window.lock().unwrap().take_if(|window| window.number == number).is_some());
        let Some(secret) = won else {
            channel.send(&refuse)?;
            return Ok(false);
        };
        channel.proved();
        self.peers.trust(id, name, &hkdf(&mine.agree(&theirs)?, &transcript, "blossom-peer-key"))?;
        channel.send(&json!({ "type": "ok", "mac": text(&mac(secret, &[b"S", &transcript])) }))?;
        Ok(true)
    }

    fn session(&self, channel: &mut Channel, hello: &Value) -> Result<bool> {
        let (peers, peer) = (&self.peers, str(hello, "deviceId")?);
        let Some(key) = peers.key(peer) else {
            channel.send(&json!({ "type": "reject" }))?;
            return Ok(false);
        };
        let (theirs, nonce) = (bytes(hello, "nonce")?, random::<32>());
        let proof = mac(&key, &[b"S", &theirs, &nonce, peer.as_bytes(), peers.id.as_bytes()]);
        channel.send(&json!({ "type": "hello", "deviceId": peers.id, "nonce": text(&nonce), "mac": text(&proof) }))?;
        if !same(&bytes(&channel.receive()?, "mac")?, &mac(&key, &[b"C", &nonce, &theirs, peers.id.as_bytes(), peer.as_bytes()])) {
            return Ok(false);
        }
        channel.proved();
        channel.encrypt(&hkdf(&key, &[theirs.as_slice(), &nonce].concat(), "blossom-session"), false);
        let want = channel.receive()?;
        channel.send(&json!({ "ops": peers.newer_than(&want["known"])?, "known": peers.known()? }))?;
        peers.receive(str(&channel.receive()?, "ops")?)?;
        peers.library.open()?.saw(peer, now_ms())?;
        channel.send(&json!({ "type": "done" }))?;
        Ok(true)
    }
}

/// The addresses of this computer on its networks, the one it uses to get out first and IPv4 before IPv6.
pub fn addresses() -> Vec<IpAddr> {
    let own = if_addrs::get_if_addrs().map_err(other).unwrap_or_default();
    let mut found: Vec<IpAddr> = own.iter().filter(|own| !own.is_loopback() && !own.is_link_local()).map(if_addrs::Interface::ip).collect();
    // Nothing is sent: this only asks the system which way it would go. Virtual networks often come first otherwise.
    let out = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|socket| socket.connect("192.0.2.1:9").and_then(|()| socket.local_addr()));
    let out = out.ok().map(|address| address.ip());
    found.sort_by_key(|address| (address.is_ipv6(), Some(*address) != out));
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;
    use crate::testing::{Device, track};

    struct Node {
        device: Device,
        peers: Arc<Peers>,
        server: Arc<Server>,
        heard: Arc<Mutex<Vec<Heard>>>,
    }

    fn patient_node(id: &str, patience: Duration) -> Node {
        let (device, heard) = (Device::new(id), Arc::new(Mutex::new(Vec::new())));
        let peers = Arc::new(Peers {
            library: device.library.opener().unwrap(),
            secrets: Secrets::in_file(device.folder.0.join("secrets")).into(),
            id: id.into(),
            name: Mutex::new(format!("Device {id}")),
            addresses: Mutex::default(),
            port: AtomicU16::new(0),
            heard: { let heard = heard.clone(); Box::new(move |news| heard.lock().unwrap().push(news)) },
        });
        Node { server: Server::start(peers.clone(), 0, patience).unwrap(), device, peers, heard }
    }

    fn node(id: &str) -> Node {
        patient_node(id, Duration::from_secs(20))
    }

    impl Node {
        fn shows(&self) -> Payload {
            let secret = random::<32>();
            self.server.open_window(vec![secret.to_vec()]);
            Payload::new(&self.peers.id, "Device", vec!["127.0.0.1".into()], self.server.port, &secret)
        }

        fn paired(&self) -> Vec<String> {
            self.device.library.paired().unwrap().into_iter().map(|peer| peer.id).collect()
        }

        fn sync(&self, with: &Node) -> Result<usize> {
            self.peers.sync("127.0.0.1", with.server.port, &with.peers.id)
        }
    }

    fn wrong(code: &Payload) -> Payload {
        Payload { secret: Payload::new("", "", vec![], 1, &random::<32>()).secret, ..code.clone() }
    }

    #[test]
    fn only_the_right_secret_pairs_and_only_once() {
        let (a, b) = (node("A"), node("B"));
        assert_eq!(b.peers.pair(&Payload::new("A", "A", vec!["127.0.0.1".into()], a.server.port, &[1; 32])), Err(rejected("the other device isn't waiting to pair")));
        let code = a.shows();
        assert_eq!(b.peers.pair(&wrong(&code)), Err(rejected("wrong pairing code")));
        assert!(b.paired().is_empty() && a.paired().is_empty());
        let paired = b.peers.pair(&code).unwrap();
        assert_eq!((paired.id.as_str(), paired.name.as_str()), ("A", "Device A"));
        assert_eq!((a.paired(), b.paired()), (vec!["B".into()], vec!["A".into()]));
        assert_eq!(a.peers.key("B"), b.peers.key("A"));
        assert_eq!(*a.heard.lock().unwrap(), [Heard::Paired("Device B".into())]);
        assert!(node("C").peers.pair(&code).is_err(), "the secret is used up");
        // Another host is tried when the first doesn't answer, and either secret is good.
        let code = a.shows();
        a.server.open_window(vec![vec![5; 8], code.secret()]);
        node("D").peers.pair(&Payload { hosts: vec!["127.0.0.1:1".into(), "127.0.0.1".into()], ..code }).unwrap();
        a.peers.forget("B").unwrap();
        assert_eq!((a.paired(), a.peers.key("B")), (vec!["D".into()], None));
        assert_eq!(b.sync(&a), Err(rejected("A refused")));
    }

    /// Says hello like someone who wants to pair, and returns the answer.
    fn knock(port: u16) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let hello = json!({ "type": "pair", "deviceId": "X", "deviceName": "X", "pub": text(&KeyPair::new().public) }).to_string();
        socket.write_all(&(hello.len() as u32).to_be_bytes()).unwrap();
        socket.write_all(hello.as_bytes()).unwrap();
        let mut length = [0; 4];
        socket.read_exact(&mut length).unwrap();
        let mut answer = vec![0; u32::from_be_bytes(length) as usize];
        socket.read_exact(&mut answer).unwrap();
        String::from_utf8(answer).unwrap()
    }

    #[test]
    fn tries_run_out_and_nothing_is_given_away_before_the_proof() {
        let (a, b) = (node("A"), node("B"));
        let code = a.shows();
        (0..3).for_each(|_| assert!(b.peers.pair(&wrong(&code)).is_err()));
        // Those that are given up count too, so nobody can keep the window open by waiting.
        for _ in 0..2 {
            let answer = knock(a.server.port);
            assert!(answer.contains("\"pub\"") && !answer.contains("mac"), "{answer}");
        }
        assert!(b.peers.pair(&code).is_err());
        let code = a.shows();
        a.server.close_window();
        assert!(b.peers.pair(&code).is_err());
    }

    #[test]
    fn strangers_get_little() {
        let a = patient_node("A", Duration::from_millis(400));
        let closed = |mut socket: TcpStream| {
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            // A reset is as good as an end.
            socket.read(&mut [0]).map_or(true, |n| n == 0)
        };
        let mut huge = TcpStream::connect(("127.0.0.1", a.server.port)).unwrap();
        huge.write_all(&(50_u32 << 20).to_be_bytes()).unwrap();
        assert!(closed(huge));
        let started = std::time::Instant::now();
        assert!(closed(TcpStream::connect(("127.0.0.1", a.server.port)).unwrap()) && started.elapsed() < Duration::from_secs(3));
        node("B").peers.pair(&a.shows()).unwrap();
    }

    #[test]
    fn an_impostor_is_found_out() {
        let (a, b) = (node("A"), node("B"));
        b.peers.pair(&a.shows()).unwrap();
        // It says it is A, and even that it knows B, but hasn't got the key.
        let impostor = node("A");
        assert_eq!(b.sync(&impostor), Err(rejected("A refused")));
        impostor.peers.secrets.put("peer.B", &text(&[9; 32])).unwrap();
        assert_eq!(b.sync(&impostor), Err(rejected("this isn't A")));
    }

    #[test]
    fn changes_get_around() {
        let (mut a, mut b, mut c) = (node("A"), node("B"), node("C"));
        b.peers.pair(&a.shows()).unwrap();
        c.peers.pair(&b.shows()).unwrap();
        (0..5).for_each(|n| a.device.library.like(track(n)).unwrap());
        (10..13).for_each(|n| b.device.library.like(track(n)).unwrap());
        assert_eq!(b.sync(&a).unwrap(), 5);
        assert!(a.device.liked() == b.device.liked() && a.device.liked().len() == 8);
        c.device.library.like(track(20)).unwrap();
        assert_eq!(c.sync(&b).unwrap(), 8, "A's too, which C never met");
        assert_eq!(b.sync(&a).unwrap(), 0);
        assert!(a.device.liked() == c.device.liked() && a.device.liked().len() == 9);
        assert!(a.heard.lock().unwrap().contains(&Heard::News));
        // Who was called knows where the caller is.
        assert_eq!(a.peers.addresses.lock().unwrap()["B"], ("127.0.0.1".into(), b.server.port));
        assert!(a.device.library.paired().unwrap()[0].last_seen.is_some());
    }

    #[test]
    fn this_computer_has_addresses() {
        assert!(addresses().iter().all(|address| !address.is_loopback()) && addresses().is_sorted_by_key(IpAddr::is_ipv6));
    }
}
