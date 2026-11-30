//! This computer's name and addresses, for the Friends page: they have to be typed on the
//! other computer. Nothing is sent or looked up on the network to find them.

use std::net::{IpAddr, Ipv4Addr};

use if_addrs::IfOperStatus;

/// The host name as the system reports it, such as `office-pc` or `Alexs-MacBook.local`.
/// Empty when it has none.
pub fn host_name() -> String {
    gethostname::gethostname().to_string_lossy().trim().to_string()
}

/// The IPv4 addresses of the network interfaces that are up. Ditto's protocol is IPv4 only.
pub fn ipv4_addresses() -> Vec<Ipv4Addr> {
    match if_addrs::get_if_addrs() {
        Ok(interfaces) => reachable(interfaces.iter().filter(|i| matches!(i.oper_status, IfOperStatus::Up | IfOperStatus::Unknown)).map(|i| i.ip())),
        Err(e) => {
            log::debug!("could not list the network interfaces: {e}");
            Vec::new()
        }
    }
}

/// The addresses another computer could use, each once: IPv4, not this computer's own
/// loopback address. Self-assigned addresses (169.254.x.x) only work on the same cable or
/// Wi-Fi and usually mean there is no real network, so they come last.
fn reachable(addresses: impl IntoIterator<Item = IpAddr>) -> Vec<Ipv4Addr> {
    let mut found: Vec<Ipv4Addr> = Vec::new();
    for address in addresses {
        let IpAddr::V4(v4) = address else { continue };
        if v4.is_loopback() || v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast() || found.contains(&v4) {
            continue;
        }
        found.push(v4);
    }
    found.sort_by_key(Ipv4Addr::is_link_local);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_another_computer_can_use_are_listed() {
        let all = ["127.0.0.1", "169.254.10.20", "::1", "192.168.1.20", "fe80::1", "10.0.0.3", "192.168.1.20", "0.0.0.0", "255.255.255.255", "224.0.0.251"];
        let listed = reachable(all.iter().map(|a| a.parse::<IpAddr>().unwrap()));
        assert_eq!(listed, vec![Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(10, 0, 0, 3), Ipv4Addr::new(169, 254, 10, 20)]);
        assert!(reachable(std::iter::empty()).is_empty());
    }

    #[test]
    fn this_computer_has_a_name_and_its_addresses_are_usable() {
        // Whatever this machine is called and connected to, the answers have the right shape.
        let name = host_name();
        assert_eq!(name, name.trim());
        for address in ipv4_addresses() {
            assert!(!address.is_loopback() && !address.is_unspecified(), "{address}");
        }
    }
}
