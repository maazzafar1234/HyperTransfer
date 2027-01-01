//! Multicast DNS advertisement and local device discovery.

use std::collections::HashMap;

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};

use std::time::{Duration, Instant};

use mdns_sd::{IfKind, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};

use super::{
    DiscoveryError, DiscoveryResult, DISCOVERY_SCAN_TIMEOUT, DISCOVERY_SERVICE_TYPE,
    TXT_FINGERPRINT_KEY, TXT_NAME_KEY, TXT_VERSION_KEY,
};

use super::network::{
    get_local_interfaces, local_ipv4_addresses, validate_local_bind_address, LocalInterface,
};

use super::peer::{LocalDevice, PeerAdvertisement, PeerRecord, PeerRegistry};

use crate::protocol::PROTOCOL_VERSION;

// ==========================================
// CLEANUP CONFIGURATION
// ==========================================

const CLEANUP_TIMEOUT: Duration = Duration::from_millis(500);

// ==========================================
// mDNS DAEMON MANAGEMENT
// ==========================================

struct MdnsDaemon {
    daemon: ServiceDaemon,
}

impl MdnsDaemon {
    fn new(addresses: &[Ipv4Addr]) -> DiscoveryResult<Self> {
        if addresses.is_empty() {
            return Err(DiscoveryError::NoLocalAddress);
        }

        let instance = Self {
            daemon: ServiceDaemon::new()?,
        };

        // Disable all interfaces first.
        instance.daemon.disable_interface(IfKind::All)?;

        // Enable only the selected local addresses.
        for address in addresses {
            instance
                .daemon
                .enable_interface(IfKind::Addr(IpAddr::V4(*address)))?;
        }

        Ok(instance)
    }
}

// ==========================================
// AUTOMATIC DAEMON CLEANUP
// ==========================================

impl Drop for MdnsDaemon {
    fn drop(&mut self) {
        if let Ok(receiver) = self.daemon.shutdown() {
            // Bound cleanup waiting time.
            let _ = receiver.recv_timeout(CLEANUP_TIMEOUT);
        }
    }
}

// ==========================================
// DEVICE ADVERTISEMENT STRUCTURE
// ==========================================

pub struct MdnsAdvertisement {
    daemon: MdnsDaemon,

    full_name: String,
}

// ==========================================
// START DEVICE ADVERTISEMENT
// ==========================================

impl MdnsAdvertisement {
    // Call this only after a real local TCP
    // pairing listener has been established.
    pub fn start(
        device: &LocalDevice,

        endpoint: SocketAddrV4,

        interfaces: &[LocalInterface],
    ) -> DiscoveryResult<Self> {
        let service = build_service_info(device, endpoint, interfaces)?;

        let full_name = service.get_fullname().to_string();

        // Advertise only on the receiver's
        // selected local network address.
        let daemon = MdnsDaemon::new(&[*endpoint.ip()])?;

        daemon.daemon.register(service)?;

        Ok(Self { daemon, full_name })
    }

    // Return the advertised full service name.
    pub fn full_name(&self) -> &str {
        &self.full_name
    }

    // Stop the advertisement by releasing ownership.
    pub fn stop(self) {
        drop(self);
    }
}

// ==========================================
// AUTOMATIC ADVERTISEMENT CLEANUP
// ==========================================

impl Drop for MdnsAdvertisement {
    fn drop(&mut self) {
        // Attempt graceful service removal.
        if let Ok(receiver) = self.daemon.daemon.unregister(&self.full_name) {
            let _ = receiver.recv_timeout(CLEANUP_TIMEOUT);
        }

        // MdnsDaemon automatically shuts down
        // after the advertisement is dropped.
    }
}

// ==========================================
// BUILD mDNS SERVICE INFORMATION
// ==========================================

fn build_service_info(
    device: &LocalDevice,

    endpoint: SocketAddrV4,

    interfaces: &[LocalInterface],
) -> DiscoveryResult<ServiceInfo> {
    // Verify that the advertised address belongs
    // to this computer.
    validate_local_bind_address(*endpoint.ip(), interfaces)?;

    if endpoint.port() == 0 {
        return Err(DiscoveryError::InvalidAddress(
            "Advertisement requires an assigned TCP port",
        ));
    }

    // Advertise public device metadata only.
    let mut properties: HashMap<String, String> = HashMap::new();

    properties.insert(TXT_NAME_KEY.to_string(), device.display_name().to_string());

    properties.insert(TXT_VERSION_KEY.to_string(), PROTOCOL_VERSION.to_string());

    properties.insert(
        TXT_FINGERPRINT_KEY.to_string(),
        device.fingerprint().to_string(),
    );

    let address = endpoint.ip().to_string();

    let mut service = ServiceInfo::new(
        DISCOVERY_SERVICE_TYPE,
        device.service_instance(),
        device.host_name(),
        address.as_str(),
        endpoint.port(),
        properties,
    )?;

    // Restrict this advertisement to the
    // selected local interface address.
    service.set_interfaces(vec![IfKind::Addr(IpAddr::V4(*endpoint.ip()))]);

    Ok(service)
}

// ==========================================
// SCAN NEARBY HYPERTRANSFER DEVICES
// ==========================================

pub fn scan_nearby_devices(local_device: &LocalDevice) -> DiscoveryResult<Vec<PeerRecord>> {
    // Detect currently available local interfaces.
    let interfaces = get_local_interfaces()?;

    let addresses = local_ipv4_addresses(&interfaces);

    // Start a temporary browsing daemon.
    let daemon = MdnsDaemon::new(&addresses)?;

    let events = daemon.daemon.browse(DISCOVERY_SERVICE_TYPE)?;

    let mut registry = PeerRegistry::new();

    let deadline = Instant::now() + DISCOVERY_SCAN_TIMEOUT;

    // Continue receiving discovery events until
    // the scan deadline is reached.
    loop {
        let now = Instant::now();

        if now >= deadline {
            break;
        }

        let remaining = deadline - now;

        match events.recv_timeout(remaining) {
            Ok(ServiceEvent::SearchStopped(_)) => {
                return Err(DiscoveryError::Mdns(
                    "Discovery stopped unexpectedly".to_string(),
                ));
            }

            Ok(event) => {
                process_discovery_event(event, local_device, &interfaces, &mut registry);
            }

            Err(error) => {
                if events.is_disconnected() {
                    return Err(DiscoveryError::Mdns(error.to_string()));
                }

                // Normal scan timeout.
                break;
            }
        }
    }

    // Stop browsing for this service.
    daemon.daemon.stop_browse(DISCOVERY_SERVICE_TYPE)?;

    Ok(registry.snapshot())
}

// ==========================================
// PROCESS mDNS DISCOVERY EVENTS
// ==========================================

fn process_discovery_event(
    event: ServiceEvent,

    local_device: &LocalDevice,

    interfaces: &[LocalInterface],

    registry: &mut PeerRegistry,
) {
    match event {
        // A complete remote service was resolved.
        ServiceEvent::ServiceResolved(service) => {
            let result = peer_from_resolved_service(&service, local_device, interfaces);

            match result {
                Ok(peer) => {
                    // The registry enforces the
                    // maximum allowed peer count.
                    let _ = registry.upsert(peer);
                }

                Err(_) => {
                    // Remove previously cached data
                    // if this advertisement is invalid.
                    registry.remove(service.get_fullname());
                }
            }
        }

        // Remove a service that is no longer available.
        ServiceEvent::ServiceRemoved(_service_type, full_name) => {
            registry.remove(&full_name);
        }

        // Other events do not change the peer list.
        _ => {}
    }
}

// ==========================================
// CONVERT RESOLVED SERVICE INTO PEER RECORD
// ==========================================

fn peer_from_resolved_service(
    service: &ResolvedService,

    local_device: &LocalDevice,

    interfaces: &[LocalInterface],
) -> DiscoveryResult<PeerRecord> {
    if !service.is_valid() {
        return Err(DiscoveryError::InvalidAdvertisement(
            "Incomplete mDNS service",
        ));
    }

    // Extract the advertised device name.
    let display_name = service
        .get_property_val_str(TXT_NAME_KEY)
        .ok_or(DiscoveryError::InvalidAdvertisement("Missing device name"))?;

    // Extract protocol version.
    let version = service.get_property_val_str(TXT_VERSION_KEY).ok_or(
        DiscoveryError::InvalidAdvertisement("Missing protocol version"),
    )?;

    // Extract the advertised public fingerprint.
    let fingerprint = service.get_property_val_str(TXT_FINGERPRINT_KEY).ok_or(
        DiscoveryError::InvalidAdvertisement("Missing device fingerprint"),
    )?;

    // IPv4-only discovery for this module.
    let addresses: Vec<Ipv4Addr> = service.get_addresses_v4().into_iter().collect();

    // Validate all metadata before returning it.
    PeerRecord::from_advertisement(
        PeerAdvertisement {
            service_name: service.get_fullname(),

            display_name,

            version,

            fingerprint,

            port: service.get_port(),

            addresses: &addresses,
        },
        local_device.fingerprint(),
        interfaces,
    )
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // Build test network interface information.
    fn test_interface(address: Ipv4Addr) -> Vec<LocalInterface> {
        vec![LocalInterface::new("test-network", address, Ipv4Addr::new(255, 255, 255, 0)).unwrap()]
    }

    // TEST 1: Verify public advertisement metadata.
    #[test]
    fn advertisement_contains_public_metadata() {
        let device = LocalDevice::new("Maaz Test Device").unwrap();

        let address = Ipv4Addr::new(192, 168, 1, 10);

        let interfaces = test_interface(address);

        let service =
            build_service_info(&device, SocketAddrV4::new(address, 50000), &interfaces).unwrap();

        assert_eq!(
            service.get_property_val_str(TXT_NAME_KEY),
            Some(device.display_name()),
        );

        assert_eq!(service.get_property_val_str(TXT_VERSION_KEY), Some("1"),);

        let fingerprint = device.fingerprint().to_string();

        assert_eq!(
            service.get_property_val_str(TXT_FINGERPRINT_KEY),
            Some(fingerprint.as_str()),
        );

        assert_eq!(service.get_port(), 50000);

        assert!(service.get_property("privateKey").is_none());
    }

    // TEST 2: Reject invalid advertisement endpoints.
    #[test]
    fn rejects_invalid_advertisement_endpoints() {
        let device = LocalDevice::generate_default().unwrap();

        let address = Ipv4Addr::new(192, 168, 1, 10);

        let interfaces = test_interface(address);

        assert!(build_service_info(&device, SocketAddrV4::new(address, 0), &interfaces,).is_err());

        assert!(build_service_info(
            &device,
            SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 99), 50000,),
            &interfaces,
        )
        .is_err());
    }

    // TEST 3: Convert a resolved service to a peer.
    #[test]
    fn converts_resolved_service_to_peer() {
        let local = LocalDevice::new("Sender").unwrap();

        let remote = LocalDevice::new("Receiver").unwrap();

        let local_ip = Ipv4Addr::new(192, 168, 1, 10);

        let remote_ip = Ipv4Addr::new(192, 168, 1, 20);

        let service = build_service_info(
            &remote,
            SocketAddrV4::new(remote_ip, 50000),
            &test_interface(remote_ip),
        )
        .unwrap()
        .as_resolved_service();

        let peer = peer_from_resolved_service(&service, &local, &test_interface(local_ip)).unwrap();

        assert_eq!(peer.display_name(), "Receiver",);

        assert_eq!(peer.endpoints()[0], SocketAddrV4::new(remote_ip, 50000),);

        assert_eq!(
            peer.advertised_fingerprint(),
            remote.fingerprint().to_string(),
        );
    }

    // TEST 4: Ignore the local device advertisement.
    #[test]
    fn ignores_local_device_advertisement() {
        let device = LocalDevice::new("Local Device").unwrap();

        let address = Ipv4Addr::new(192, 168, 1, 10);

        let interfaces = test_interface(address);

        let service = build_service_info(&device, SocketAddrV4::new(address, 50000), &interfaces)
            .unwrap()
            .as_resolved_service();

        assert!(peer_from_resolved_service(&service, &device, &interfaces,).is_err());
    }

    // TEST 5: Handle device discovery and removal.
    #[test]
    fn resolved_and_removed_events_update_registry() {
        let local = LocalDevice::new("Sender").unwrap();

        let remote = LocalDevice::new("Receiver").unwrap();

        let local_ip = Ipv4Addr::new(192, 168, 1, 10);

        let remote_ip = Ipv4Addr::new(192, 168, 1, 20);

        let interfaces = test_interface(local_ip);

        let service = build_service_info(
            &remote,
            SocketAddrV4::new(remote_ip, 50000),
            &test_interface(remote_ip),
        )
        .unwrap()
        .as_resolved_service();

        let full_name = service.get_fullname().to_string();

        let mut registry = PeerRegistry::new();

        process_discovery_event(
            ServiceEvent::ServiceResolved(Box::new(service)),
            &local,
            &interfaces,
            &mut registry,
        );

        assert_eq!(registry.len(), 1);

        process_discovery_event(
            ServiceEvent::ServiceRemoved(DISCOVERY_SERVICE_TYPE.to_string(), full_name),
            &local,
            &interfaces,
            &mut registry,
        );

        assert!(registry.is_empty());
    }

    // TEST 6: Reject missing advertisement metadata.
    #[test]
    fn rejects_missing_advertisement_metadata() {
        let local = LocalDevice::new("Local Device").unwrap();

        let properties: HashMap<String, String> = HashMap::new();

        let service = ServiceInfo::new(
            DISCOVERY_SERVICE_TYPE,
            "incomplete-device",
            "incomplete-device.local.",
            "192.168.1.20",
            50000,
            properties,
        )
        .unwrap()
        .as_resolved_service();

        assert!(peer_from_resolved_service(
            &service,
            &local,
            &test_interface(Ipv4Addr::new(192, 168, 1, 10)),
        )
        .is_err());
    }

    // TEST 7: Reject unsupported remote subnets.
    #[test]
    fn rejects_remote_service_outside_local_subnet() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let local_ip = Ipv4Addr::new(192, 168, 1, 10);

        let remote_ip = Ipv4Addr::new(192, 168, 2, 20);

        let service = build_service_info(
            &remote,
            SocketAddrV4::new(remote_ip, 50000),
            &test_interface(remote_ip),
        )
        .unwrap()
        .as_resolved_service();

        assert!(matches!(
            peer_from_resolved_service(&service, &local, &test_interface(local_ip),),
            Err(DiscoveryError::NotOnLocalNetwork)
        ));
    }
}
