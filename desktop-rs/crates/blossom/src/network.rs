// SPDX-License-Identifier: AGPL-3.0-or-later
//! `NetworkMonitor.desktop.kt`: looks every 15 seconds whether there is a network. Nothing is sent but a question for
//! the address of YouTube Music, and only if the system has a way out at all.

use std::net::{ToSocketAddrs, UdpSocket};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(15);
const HOST: &str = "music.youtube.com";

/// Whether packets would leave this computer. `connect` on such a socket sends none.
fn has_route() -> bool {
    let out = |from: &str, to: &str| UdpSocket::bind((from, 0)).and_then(|socket| socket.connect((to, 53))).is_ok();
    out("0.0.0.0", "1.1.1.1") || out("::", "2606:4700:4700::1111")
}

fn is_online() -> bool {
    // Behind a proxy, names may only be known to that.
    let proxy = ["https_proxy", "HTTPS_PROXY"].into_iter().find_map(|name| std::env::var(name).ok());
    let proxy = proxy.and_then(|address| url::Url::parse(&address).ok()?.host_str().map(|host| host.trim_matches(['[', ']']).to_owned()));
    has_route() && (proxy.as_deref().unwrap_or(HOST), 443).to_socket_addrs().is_ok_and(|mut found| found.next().is_some())
}

/// `tell` hears of every look, not only of changes.
pub fn watch(tell: impl Fn(bool) + Send + 'static) {
    // To try the app without a network.
    let forced = std::env::var_os("BLOSSOM_FORCE_OFFLINE").is_some();
    let watch = move || {
        if forced {
            return tell(false);
        }
        loop {
            tell(is_online());
            std::thread::sleep(EVERY);
        }
    };
    let _ = std::thread::Builder::new().name("network".into()).stack_size(256 * 1024).spawn(watch);
}
