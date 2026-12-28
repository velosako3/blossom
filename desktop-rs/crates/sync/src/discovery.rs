// SPDX-License-Identifier: AGPL-3.0-or-later
//! `PeerDiscovery`: paired devices find each other again when an address has changed. Only the ID of a device is
//! announced, never its name.

use std::sync::Arc;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::lan::Peers;
use crate::{Result, other};

const SERVICE: &str = "_blossom._tcp.local.";

/// Announces this device and listens for the others, on threads of their own, until the app ends.
pub fn start(peers: Arc<Peers>, port: u16) -> Result<()> {
    let daemon = ServiceDaemon::new().map_err(other)?;
    let name = format!("blossom-{}", peers.id);
    let service = ServiceInfo::new(SERVICE, &name, &format!("{name}.local."), (), port, &[("d", peers.id.as_str())][..]).map_err(other)?;
    daemon.register(service.enable_addr_auto()).map_err(other)?;
    let found = daemon.browse(SERVICE).map_err(other)?;
    std::thread::Builder::new().name("discovery".into()).stack_size(256 * 1024).spawn(move || {
        // Would stop if it were dropped.
        let _daemon = daemon;
        while let Ok(event) = found.recv() {
            let ServiceEvent::ServiceResolved(service) = event else { continue };
            let Some(id) = service.txt_properties.get_property_val_str("d") else { continue };
            let host = service.addresses.iter().map(mdns_sd::ScopedIp::to_ip_addr).min_by_key(std::net::IpAddr::is_ipv6);
            if let Some(host) = host.filter(|_| id != peers.id && peers.key(id).is_some()) {
                peers.know_address(id, &host.to_string(), service.port);
            }
        }
    })?;
    Ok(())
}
