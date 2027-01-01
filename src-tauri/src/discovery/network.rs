//! Local network interface and peer address validation.

use std::net::{Ipv4Addr, SocketAddrV4};

use if_addrs::{get_if_addrs, IfAddr};

use serde::Serialize;

use super::{DiscoveryError, DiscoveryResult};

// ==========================================
// LOCAL NETWORK INTERFACE
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalInterface {
    pub name: String,

    pub address: Ipv4Addr,

    pub netmask: Ipv4Addr,

    pub prefix_length: u8,
}

// ==========================================
// LOCAL INTERFACE IMPLEMENTATION
// ==========================================

impl LocalInterface {
    pub fn new(
        name: impl Into<String>,

        address: Ipv4Addr,

        netmask: Ipv4Addr,
    ) -> DiscoveryResult<Self> {
        // Only supported private and link-local
        // IPv4 addresses are accepted.
        if !is_supported_local_ip(address) {
            return Err(DiscoveryError::NotOnLocalNetwork);
        }

        // Validate contiguous subnet mask.
        let prefix_length = validate_netmask(netmask)?;

        // Reject network or broadcast addresses.
        if !is_valid_host_address(address, netmask, prefix_length) {
            return Err(DiscoveryError::InvalidAddress(
                "Interface address is not a valid host address",
            ));
        }

        Ok(Self {
            name: name.into(),

            address,

            netmask,

            prefix_length,
        })
    }

    // ==========================================
    // NETWORK ADDRESS
    // ==========================================

    pub fn network_address(&self) -> Ipv4Addr {
        let address = u32::from(self.address);

        let mask = u32::from(self.netmask);

        Ipv4Addr::from(address & mask)
    }

    // ==========================================
    // CHECK WHETHER A PEER IS ON THIS SUBNET
    // ==========================================

    pub fn contains_peer(&self, peer: Ipv4Addr) -> bool {
        // Reject unsupported addresses.
        if !is_supported_local_ip(peer) {
            return false;
        }

        // The interface itself is not a peer.
        if peer == self.address {
            return false;
        }

        // Reject invalid destination host addresses.
        if !is_valid_host_address(peer, self.netmask, self.prefix_length) {
            return false;
        }

        let mask = u32::from(self.netmask);

        let local_network = u32::from(self.address) & mask;

        let peer_network = u32::from(peer) & mask;

        local_network == peer_network
    }
}

// ==========================================
// SUPPORTED LOCAL IP ADDRESSES
// ==========================================

pub fn is_supported_local_ip(address: Ipv4Addr) -> bool {
    // Private IPv4 networks:
    //
    // 10.0.0.0/8
    // 172.16.0.0/12
    // 192.168.0.0/16
    //
    // Link-local IPv4:
    // 169.254.0.0/16

    address.is_private() || address.is_link_local()
}

// ==========================================
// NETMASK VALIDATION
// ==========================================

fn validate_netmask(netmask: Ipv4Addr) -> DiscoveryResult<u8> {
    let mask = u32::from(netmask);

    let prefix = mask.leading_ones();

    // Reject zero-length networks and
    // single-address interfaces.
    if !(1..=31).contains(&prefix) {
        return Err(DiscoveryError::InvalidAddress(
            "Unsupported IPv4 subnet prefix",
        ));
    }

    let expected_mask = u32::MAX << (32 - prefix);

    // Reject non-contiguous subnet masks.
    if mask != expected_mask {
        return Err(DiscoveryError::InvalidAddress(
            "Subnet mask is not contiguous",
        ));
    }

    Ok(prefix as u8)
}

// ==========================================
// VALID HOST ADDRESS CHECK
// ==========================================

fn is_valid_host_address(address: Ipv4Addr, netmask: Ipv4Addr, prefix_length: u8) -> bool {
    // /31 point-to-point networks allow both addresses.
    if prefix_length == 31 {
        return true;
    }

    let address = u32::from(address);

    let mask = u32::from(netmask);

    let network = address & mask;

    let broadcast = network | !mask;

    address != network && address != broadcast
}

// ==========================================
// LOCAL NETWORK INTERFACE DETECTION
// ==========================================

pub fn get_local_interfaces() -> DiscoveryResult<Vec<LocalInterface>> {
    let interfaces = get_if_addrs()?;

    let mut local_interfaces = Vec::new();

    for interface in interfaces {
        // Module 04 initially supports IPv4.
        let IfAddr::V4(address) = interface.addr else {
            continue;
        };

        // Convert only supported local interfaces.
        let result = LocalInterface::new(interface.name, address.ip, address.netmask);

        if let Ok(local_interface) = result {
            local_interfaces.push(local_interface);
        }
    }

    // Return interfaces in a predictable order.
    local_interfaces.sort_by(|first, second| {
        first
            .address
            .cmp(&second.address)
            .then_with(|| first.name.cmp(&second.name))
            .then_with(|| first.netmask.cmp(&second.netmask))
    });

    // Remove identical entries.
    local_interfaces.dedup();

    if local_interfaces.is_empty() {
        return Err(DiscoveryError::NoLocalAddress);
    }

    Ok(local_interfaces)
}

// ==========================================
// GET UNIQUE LOCAL IPV4 ADDRESSES
// ==========================================

pub fn local_ipv4_addresses(interfaces: &[LocalInterface]) -> Vec<Ipv4Addr> {
    let mut addresses: Vec<Ipv4Addr> = interfaces
        .iter()
        .map(|interface| interface.address)
        .collect();

    addresses.sort();

    addresses.dedup();

    addresses
}

// ==========================================
// VALIDATE LOCAL BIND ADDRESS
// ==========================================

pub fn validate_local_bind_address(
    address: Ipv4Addr,

    interfaces: &[LocalInterface],
) -> DiscoveryResult<()> {
    if interfaces
        .iter()
        .any(|interface| interface.address == address)
    {
        return Ok(());
    }

    Err(DiscoveryError::InvalidAddress(
        "Bind address does not belong to a supported local interface",
    ))
}

// ==========================================
// VALIDATE PEER NETWORK ENDPOINT
// ==========================================

pub fn validate_peer_endpoint(
    endpoint: SocketAddrV4,

    interfaces: &[LocalInterface],
) -> DiscoveryResult<()> {
    let peer_ip = *endpoint.ip();

    // A remote TCP port cannot be zero.
    if endpoint.port() == 0 {
        return Err(DiscoveryError::InvalidAddress("Remote port cannot be zero"));
    }

    // Reject public or unsupported IP addresses.
    if !is_supported_local_ip(peer_ip) {
        return Err(DiscoveryError::NotOnLocalNetwork);
    }

    // Reject connections to any of our own addresses.
    if interfaces
        .iter()
        .any(|interface| interface.address == peer_ip)
    {
        return Err(DiscoveryError::InvalidAddress(
            "Cannot pair with the local device itself",
        ));
    }

    // Require a supported local subnet.
    if !interfaces
        .iter()
        .any(|interface| interface.contains_peer(peer_ip))
    {
        return Err(DiscoveryError::NotOnLocalNetwork);
    }

    Ok(())
}

// ==========================================
// MANUAL IP CONNECTION VALIDATION
// ==========================================

pub fn parse_manual_endpoint(
    input: &str,

    interfaces: &[LocalInterface],
) -> DiscoveryResult<SocketAddrV4> {
    // Require a literal IPv4 address and TCP port.
    // DNS hostnames are intentionally not resolved.
    let endpoint = input.trim().parse::<SocketAddrV4>().map_err(|_| {
        DiscoveryError::InvalidAddress(
            "Enter an IPv4 address and port, for example 192.168.1.20:50000",
        )
    })?;

    validate_peer_endpoint(endpoint, interfaces)?;

    Ok(endpoint)
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // Helper interface for local network tests.
    fn test_interface() -> LocalInterface {
        LocalInterface::new(
            "test-wifi",
            Ipv4Addr::new(192, 168, 1, 10),
            Ipv4Addr::new(255, 255, 255, 0),
        )
        .unwrap()
    }

    // TEST 1: Supported local IP ranges.
    #[test]
    fn validates_supported_local_addresses() {
        let valid_addresses = [
            Ipv4Addr::new(10, 0, 0, 10),
            Ipv4Addr::new(172, 16, 0, 10),
            Ipv4Addr::new(192, 168, 1, 10),
            Ipv4Addr::new(169, 254, 20, 10),
        ];

        for address in valid_addresses {
            assert!(is_supported_local_ip(address));
        }

        let invalid_addresses = [
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(0, 0, 0, 0),
            Ipv4Addr::new(224, 0, 0, 1),
            Ipv4Addr::new(255, 255, 255, 255),
        ];

        for address in invalid_addresses {
            assert!(!is_supported_local_ip(address));
        }
    }

    // TEST 2: Reject invalid subnet masks.
    #[test]
    fn rejects_invalid_network_masks() {
        let address = Ipv4Addr::new(192, 168, 1, 10);

        let invalid_masks = [
            Ipv4Addr::new(0, 0, 0, 0),
            Ipv4Addr::new(255, 0, 255, 0),
            Ipv4Addr::new(255, 255, 255, 255),
        ];

        for mask in invalid_masks {
            assert!(LocalInterface::new("test", address, mask,).is_err());
        }
    }

    // TEST 3: Validate subnet membership.
    #[test]
    fn validates_peer_subnet_membership() {
        let interface = test_interface();

        assert_eq!(interface.prefix_length, 24,);

        assert_eq!(interface.network_address(), Ipv4Addr::new(192, 168, 1, 0),);

        assert!(interface.contains_peer(Ipv4Addr::new(192, 168, 1, 20)));

        let invalid_peers = [
            Ipv4Addr::new(192, 168, 2, 20),
            Ipv4Addr::new(192, 168, 1, 10),
            Ipv4Addr::new(192, 168, 1, 0),
            Ipv4Addr::new(192, 168, 1, 255),
        ];

        for peer in invalid_peers {
            assert!(!interface.contains_peer(peer));
        }
    }

    // TEST 4: Point-to-point network support.
    #[test]
    fn supports_point_to_point_subnets() {
        let interface = LocalInterface::new(
            "direct-ethernet",
            Ipv4Addr::new(192, 168, 1, 10),
            Ipv4Addr::new(255, 255, 255, 254),
        )
        .unwrap();

        assert_eq!(interface.prefix_length, 31);

        assert!(interface.contains_peer(Ipv4Addr::new(192, 168, 1, 11)));
    }

    // TEST 5: Manual connection address validation.
    #[test]
    fn validates_manual_endpoints() {
        let interfaces = vec![test_interface()];

        let endpoint = parse_manual_endpoint("192.168.1.20:50000", &interfaces).unwrap();

        assert_eq!(*endpoint.ip(), Ipv4Addr::new(192, 168, 1, 20),);

        assert_eq!(endpoint.port(), 50000);

        let invalid_endpoints = [
            "8.8.8.8:50000",
            "192.168.2.20:50000",
            "192.168.1.10:50000",
            "192.168.1.20:0",
            "localhost:50000",
            "example.com:50000",
            "192.168.1.20",
            "[::1]:50000",
        ];

        for endpoint in invalid_endpoints {
            assert!(parse_manual_endpoint(endpoint, &interfaces,).is_err());
        }
    }

    // TEST 6: Validate local bind addresses and
    // reject connections to the local computer.
    #[test]
    fn rejects_local_device_as_remote_peer() {
        let first = test_interface();

        let second = LocalInterface::new(
            "test-ethernet",
            Ipv4Addr::new(192, 168, 1, 11),
            Ipv4Addr::new(255, 255, 255, 0),
        )
        .unwrap();

        let interfaces = vec![first, second];

        let own_address = Ipv4Addr::new(192, 168, 1, 11);

        assert!(
            validate_peer_endpoint(SocketAddrV4::new(own_address, 50000,), &interfaces,).is_err()
        );

        assert!(validate_local_bind_address(own_address, &interfaces,).is_ok());

        assert!(validate_local_bind_address(Ipv4Addr::new(192, 168, 1, 99), &interfaces,).is_err());
    }

    // TEST 7: Link-local address support.
    #[test]
    fn supports_link_local_networks() {
        let interface = LocalInterface::new(
            "direct-connection",
            Ipv4Addr::new(169, 254, 10, 1),
            Ipv4Addr::new(255, 255, 0, 0),
        )
        .unwrap();

        assert!(interface.contains_peer(Ipv4Addr::new(169, 254, 20, 2)));
    }

    // TEST 8: Remove duplicate local addresses.
    #[test]
    fn returns_unique_local_addresses() {
        let interface = test_interface();

        let interfaces = vec![interface.clone(), interface];

        let addresses = local_ipv4_addresses(&interfaces);

        assert_eq!(addresses.len(), 1);

        assert_eq!(addresses[0], Ipv4Addr::new(192, 168, 1, 10),);
    }
}
