//! One line that tells a device or a renter everything needed to reach a hub:
//! where to connect, and which bridge and hub to trust.
use std::net::SocketAddr;

#[derive(Debug, Clone, PartialEq)]
pub struct Invite {
    pub address: SocketAddr,
    pub bridge: String,
    pub hub: String,
}

fn id_ok(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Invite {
    pub fn code(&self) -> String {
        format!("EYAD1-{}-{}-{}", self.address, self.bridge, self.hub)
    }

    /// Surrounding spaces and quotes from copy and paste are ignored.
    pub fn parse(code: &str) -> Option<Invite> {
        let code = code.trim().trim_matches(['"', '\'']);
        let (address, rest) = code.strip_prefix("EYAD1-")?.split_once('-')?;
        let (bridge, hub) = rest.split_once('-')?;
        let address: SocketAddr = address.parse().ok()?;
        (id_ok(bridge) && id_ok(hub) && address.port() != 0 && !address.ip().is_unspecified())
            .then(|| Invite { address, bridge: bridge.into(), hub: hub.into() })
    }
}
