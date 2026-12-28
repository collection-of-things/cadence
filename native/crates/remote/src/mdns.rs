use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceInfo};

/// One mDNS announcement. Dropping it without stopping would leave the daemon
/// thread alive, so ownership always ends in `stop_blocking`.
pub(crate) struct MdnsAdvertisement {
    daemon: ServiceDaemon,
}

impl MdnsAdvertisement {
    pub(crate) fn start(port: u16, host_id: &str, host_name: &str) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        // The service itself supplies the A/AAAA records, so the SRV target only
        // has to be a valid unique local name, not the machine's configured DNS host.
        let target = format!("cadence-{}.local.", host_id.replace('-', ""));
        let instance = format!("Cadence on {host_name}");
        let properties = [("id", host_id), ("v", "1")];
        let info = ServiceInfo::new("_cadence._tcp.local.", &instance, &target, "", port, &properties[..]).ok()?.enable_addr_auto();
        daemon.register(info).ok()?;
        Some(Self { daemon })
    }

    pub(crate) fn stop_blocking(self) {
        if let Ok(done) = self.daemon.shutdown() {
            let _ = done.recv_timeout(Duration::from_secs(1));
        }
    }
}
