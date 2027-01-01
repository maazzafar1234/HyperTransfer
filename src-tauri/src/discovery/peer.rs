//! Local device identity and discovered peer management.

use std::collections::{BTreeSet, HashMap};

use std::net::{Ipv4Addr, SocketAddrV4};

use serde::Serialize;

use uuid::Uuid;

use super::{
    DiscoveryError, DiscoveryResult, DEFAULT_DEVICE_NAME, DISCOVERY_SERVICE_TYPE,
    MAX_DEVICE_NAME_BYTES, MAX_DISCOVERED_PEERS, MAX_PEER_ADDRESSES,
};

use super::network::{validate_peer_endpoint, LocalInterface};

use crate::protocol::PROTOCOL_VERSION;

use crate::security::identity::{DeviceFingerprint, DeviceIdentity};

// ==========================================
// LOCAL DEVICE INFORMATION
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDeviceInfo {
    pub name: String,

    pub fingerprint: String,

    pub protocol_version: u16,
}

// ==========================================
// LOCAL DEVICE
// ==========================================

// Do not derive Debug or Serialize because the
// device identity contains private key material.

pub struct LocalDevice {
    display_name: String,

    service_instance: String,

    host_name: String,

    identity: DeviceIdentity,
}

// ==========================================
// LOCAL DEVICE IMPLEMENTATION
// ==========================================

impl LocalDevice {
    // Generate a default device name and identity.
    pub fn generate_default() -> DiscoveryResult<Self> {
        let id = Uuid::new_v4();

        let id_text = id.simple().to_string();

        let display_name = format!("{}-{}", DEFAULT_DEVICE_NAME, &id_text[..8],);

        Self::create(display_name, id)
    }

    // Create a device using a custom display name.
    pub fn new(display_name: impl Into<String>) -> DiscoveryResult<Self> {
        Self::create(display_name.into(), Uuid::new_v4())
    }

    // ==========================================
    // CREATE LOCAL DEVICE
    // ==========================================

    fn create(display_name: String, id: Uuid) -> DiscoveryResult<Self> {
        validate_device_name(&display_name)?;

        let identity = DeviceIdentity::generate()?;

        let id_text = id.simple().to_string();

        let service_instance = format!("{}-{}", DEFAULT_DEVICE_NAME, id_text,);

        let host_name = format!("ht-{}.local.", id_text,);

        Ok(Self {
            display_name,

            service_instance,

            host_name,

            identity,
        })
    }

    // ==========================================
    // DEVICE INFORMATION ACCESS
    // ==========================================

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn service_instance(&self) -> &str {
        &self.service_instance
    }

    pub fn host_name(&self) -> &str {
        &self.host_name
    }

    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    pub fn fingerprint(&self) -> DeviceFingerprint {
        self.identity.fingerprint()
    }

    // Return public device information only.
    pub fn info(&self) -> LocalDeviceInfo {
        LocalDeviceInfo {
            name: self.display_name.clone(),

            fingerprint: self.fingerprint().to_string(),

            protocol_version: PROTOCOL_VERSION,
        }
    }
}

// ==========================================
// DEVICE NAME VALIDATION
// ==========================================

pub fn validate_device_name(name: &str) -> DiscoveryResult<()> {
    if name.trim().is_empty() {
        return Err(DiscoveryError::InvalidDevice("Device name cannot be empty"));
    }

    if name.len() > MAX_DEVICE_NAME_BYTES {
        return Err(DiscoveryError::InvalidDevice(
            "Device name exceeds maximum length",
        ));
    }

    if name.trim() != name {
        return Err(DiscoveryError::InvalidDevice(
            "Device name has invalid surrounding whitespace",
        ));
    }

    if name.chars().any(|character| {
        character.is_control()
            || matches!(

                character,

                '\u{202A}'..='\u{202E}'

                    | '\u{2066}'..='\u{2069}'

            )
    }) {
        return Err(DiscoveryError::InvalidDevice(
            "Device name contains prohibited characters",
        ));
    }

    Ok(())
}

// ==========================================
// PEER ADVERTISEMENT
// ==========================================

// Information obtained from an untrusted
// local network service advertisement.

#[derive(Debug, Clone, Copy)]
pub struct PeerAdvertisement<'a> {
    pub service_name: &'a str,

    pub display_name: &'a str,

    pub version: &'a str,

    pub fingerprint: &'a str,

    pub port: u16,

    pub addresses: &'a [Ipv4Addr],
}

// ==========================================
// VALIDATED PEER RECORD
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerRecord {
    service_name: String,

    display_name: String,

    advertised_fingerprint: String,

    protocol_version: u16,

    endpoints: Vec<SocketAddrV4>,
}

// ==========================================
// PEER RECORD IMPLEMENTATION
// ==========================================

impl PeerRecord {
    // Validate a discovered device advertisement.
    //
    // Validated discovery metadata does not mean
    // the device has been authenticated.

    pub fn from_advertisement(
        advertisement: PeerAdvertisement<'_>,

        local_fingerprint: DeviceFingerprint,

        interfaces: &[LocalInterface],
    ) -> DiscoveryResult<Self> {
        // Validate service identifier.
        let service_name = validate_service_name(advertisement.service_name)?;

        // Validate device display name.
        validate_device_name(advertisement.display_name)?;

        // Validate protocol compatibility.
        let protocol_version = advertisement
            .version
            .parse::<u16>()
            .map_err(|_| DiscoveryError::InvalidAdvertisement("Invalid protocol version"))?;

        if protocol_version != PROTOCOL_VERSION {
            return Err(DiscoveryError::InvalidAdvertisement(
                "Unsupported protocol version",
            ));
        }

        // Parse advertised device fingerprint.
        let fingerprint: DeviceFingerprint = advertisement
            .fingerprint
            .parse()
            .map_err(|_| DiscoveryError::InvalidAdvertisement("Invalid advertised fingerprint"))?;

        // Ignore our own identity advertisements.
        if fingerprint == local_fingerprint {
            return Err(DiscoveryError::InvalidAdvertisement(
                "Ignoring the local device",
            ));
        }

        // Reject invalid remote port numbers.
        if advertisement.port == 0 {
            return Err(DiscoveryError::InvalidAdvertisement("Invalid peer port"));
        }

        // ==========================================
        // VALIDATE AND DEDUPLICATE PEER ADDRESSES
        // ==========================================

        let mut endpoints = BTreeSet::new();

        for address in advertisement.addresses {
            let endpoint = SocketAddrV4::new(*address, advertisement.port);

            if validate_peer_endpoint(endpoint, interfaces).is_ok() {
                endpoints.insert(endpoint);

                // Keep memory and address counts bounded.
                if endpoints.len() > MAX_PEER_ADDRESSES {
                    endpoints.pop_last();
                }
            }
        }

        if endpoints.is_empty() {
            return Err(DiscoveryError::NotOnLocalNetwork);
        }

        Ok(Self {
            service_name,

            display_name: advertisement.display_name.to_string(),

            advertised_fingerprint: fingerprint.to_string(),

            protocol_version,

            endpoints: endpoints.into_iter().collect(),
        })
    }

    // ==========================================
    // PEER INFORMATION ACCESS
    // ==========================================

    pub fn service_name(&self) -> &str {
        &self.service_name
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn advertised_fingerprint(&self) -> &str {
        &self.advertised_fingerprint
    }

    pub fn endpoints(&self) -> &[SocketAddrV4] {
        &self.endpoints
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }
}

// ==========================================
// SERVICE NAME VALIDATION
// ==========================================

fn validate_service_name(service_name: &str) -> DiscoveryResult<String> {
    if service_name.len() > 255
        || !service_name.is_ascii()
        || service_name.chars().any(char::is_control)
    {
        return Err(DiscoveryError::InvalidAdvertisement(
            "Invalid service identifier",
        ));
    }

    // DNS service names are case-insensitive.
    let normalized = service_name.to_ascii_lowercase();

    let expected_suffix = format!(".{}", DISCOVERY_SERVICE_TYPE,);

    let instance = normalized.strip_suffix(expected_suffix.as_str()).ok_or(
        DiscoveryError::InvalidAdvertisement("Unexpected discovery service type"),
    )?;

    if instance.is_empty()
        || instance.len() > 63
        || instance.contains('.')
        || instance.contains('\\')
    {
        return Err(DiscoveryError::InvalidAdvertisement(
            "Invalid service instance name",
        ));
    }

    Ok(normalized)
}

// ==========================================
// DISCOVERED PEER REGISTRY
// ==========================================

#[derive(Debug, Default)]
pub struct PeerRegistry {
    peers: HashMap<String, PeerRecord>,
}

// ==========================================
// REGISTRY IMPLEMENTATION
// ==========================================

impl PeerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    // ==========================================
    // INSERT OR UPDATE DISCOVERED DEVICE
    // ==========================================

    pub fn upsert(&mut self, peer: PeerRecord) -> DiscoveryResult<()> {
        let key = peer.service_name().to_string();

        // Existing records may be updated.
        // New records are subject to the peer limit.
        if !self.peers.contains_key(&key) && self.peers.len() >= MAX_DISCOVERED_PEERS {
            return Err(DiscoveryError::PeerLimitReached);
        }

        self.peers.insert(key, peer);

        Ok(())
    }

    // ==========================================
    // REMOVE DISCONNECTED DEVICE
    // ==========================================

    pub fn remove(&mut self, service_name: &str) -> Option<PeerRecord> {
        self.peers.remove(&service_name.to_ascii_lowercase())
    }

    // ==========================================
    // GET DISCOVERED DEVICES
    // ==========================================

    pub fn snapshot(&self) -> Vec<PeerRecord> {
        let mut peers: Vec<PeerRecord> = self.peers.values().cloned().collect();

        peers.sort_by(|first, second| {
            first
                .display_name()
                .to_lowercase()
                .cmp(&second.display_name().to_lowercase())
                .then_with(|| first.service_name().cmp(second.service_name()))
        });

        peers
    }

    // Return the total discovered peer count.
    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    // Clear all discovered records.
    pub fn clear(&mut self) {
        self.peers.clear();
    }
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // Helper local network interface.
    fn test_interfaces() -> Vec<LocalInterface> {
        vec![LocalInterface::new(
            "test-wifi",
            Ipv4Addr::new(192, 168, 1, 10),
            Ipv4Addr::new(255, 255, 255, 0),
        )
        .unwrap()]
    }

    // Helper discovered peer record.
    fn test_peer(
        service_name: &str,

        name: &str,

        local: &LocalDevice,

        remote: &LocalDevice,
    ) -> PeerRecord {
        let fingerprint = remote.fingerprint().to_string();

        PeerRecord::from_advertisement(
            PeerAdvertisement {
                service_name,

                display_name: name,

                version: "1",

                fingerprint: &fingerprint,

                port: 50000,

                addresses: &[Ipv4Addr::new(192, 168, 1, 20)],
            },
            local.fingerprint(),
            &test_interfaces(),
        )
        .unwrap()
    }

    // TEST 1: Local device identity.
    #[test]
    fn creates_local_device_information() {
        let device = LocalDevice::generate_default().unwrap();

        let info = device.info();

        assert!(info.name.starts_with(DEFAULT_DEVICE_NAME));

        assert_eq!(info.fingerprint.len(), 64);

        assert_eq!(info.protocol_version, PROTOCOL_VERSION,);

        assert!(device.host_name().ends_with(".local."));

        let json = serde_json::to_value(&info).unwrap();

        assert!(json.get("privateKey").is_none());

        assert!(json.get("identity").is_none());
    }

    // TEST 2: Device name validation.
    #[test]
    fn validates_device_display_names() {
        assert!(validate_device_name("Maaz's Mac").is_ok());

        assert!(validate_device_name("Workstation").is_ok());

        let invalid_names = [
            "",
            " ",
            " Mac",
            "Mac ",
            "Mac\nComputer",
            "Mac\0",
            "Mac\u{202E}",
        ];

        for name in invalid_names {
            assert!(validate_device_name(name).is_err());
        }

        let oversized = "a".repeat(MAX_DEVICE_NAME_BYTES + 1);

        assert!(validate_device_name(&oversized).is_err());
    }

    // TEST 3: Validate a peer advertisement.
    #[test]
    fn creates_valid_peer_record() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let peer = test_peer(
            "Remote._hypertransfer._tcp.local.",
            "Remote",
            &local,
            &remote,
        );

        assert_eq!(peer.display_name(), "Remote",);

        assert_eq!(peer.endpoints().len(), 1);

        assert_eq!(peer.endpoints()[0].port(), 50000,);

        assert_eq!(
            peer.advertised_fingerprint(),
            remote.fingerprint().to_string(),
        );
    }

    // TEST 4: Reject invalid advertisements.
    #[test]
    fn rejects_invalid_advertisements() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let fingerprint = remote.fingerprint().to_string();

        let valid = PeerAdvertisement {
            service_name: "Remote._hypertransfer._tcp.local.",

            display_name: "Remote",

            version: "1",

            fingerprint: &fingerprint,

            port: 50000,

            addresses: &[Ipv4Addr::new(192, 168, 1, 20)],
        };

        let invalid_advertisements = [
            PeerAdvertisement {
                version: "999",

                ..valid
            },
            PeerAdvertisement {
                fingerprint: "invalid",

                ..valid
            },
            PeerAdvertisement { port: 0, ..valid },
            PeerAdvertisement {
                display_name: "",

                ..valid
            },
            PeerAdvertisement {
                service_name: "Remote._unknown._tcp.local.",

                ..valid
            },
        ];

        for advertisement in invalid_advertisements {
            assert!(PeerRecord::from_advertisement(
                advertisement,
                local.fingerprint(),
                &test_interfaces(),
            )
            .is_err());
        }

        // Ignore our own discovery advertisement.
        let own_fingerprint = local.fingerprint().to_string();

        assert!(PeerRecord::from_advertisement(
            PeerAdvertisement {
                fingerprint: &own_fingerprint,

                ..valid
            },
            local.fingerprint(),
            &test_interfaces(),
        )
        .is_err());
    }

    // TEST 5: Reject non-local peer addresses.
    #[test]
    fn rejects_non_local_peer_addresses() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let fingerprint = remote.fingerprint().to_string();

        let result = PeerRecord::from_advertisement(
            PeerAdvertisement {
                service_name: "Remote._hypertransfer._tcp.local.",

                display_name: "Remote",

                version: "1",

                fingerprint: &fingerprint,

                port: 50000,

                addresses: &[Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(192, 168, 2, 20)],
            },
            local.fingerprint(),
            &test_interfaces(),
        );

        assert!(matches!(result, Err(DiscoveryError::NotOnLocalNetwork)));
    }

    // TEST 6: Enforce address limits.
    #[test]
    fn limits_and_deduplicates_peer_addresses() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let fingerprint = remote.fingerprint().to_string();

        let mut addresses: Vec<Ipv4Addr> = (20_u8..40_u8)
            .map(|value| Ipv4Addr::new(192, 168, 1, value))
            .collect();

        addresses.push(Ipv4Addr::new(192, 168, 1, 20));

        let peer = PeerRecord::from_advertisement(
            PeerAdvertisement {
                service_name: "Remote._hypertransfer._tcp.local.",

                display_name: "Remote",

                version: "1",

                fingerprint: &fingerprint,

                port: 50000,

                addresses: &addresses,
            },
            local.fingerprint(),
            &test_interfaces(),
        )
        .unwrap();

        assert_eq!(peer.endpoints().len(), MAX_PEER_ADDRESSES,);
    }

    // TEST 7: Update and remove discovered peers.
    #[test]
    fn registry_updates_and_removes_peers() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let mut registry = PeerRegistry::new();

        let first = test_peer(
            "Remote._hypertransfer._tcp.local.",
            "Original name",
            &local,
            &remote,
        );

        registry.upsert(first).unwrap();

        let updated = test_peer(
            "REMOTE._hypertransfer._tcp.local.",
            "Updated name",
            &local,
            &remote,
        );

        registry.upsert(updated).unwrap();

        assert_eq!(registry.len(), 1);

        assert_eq!(registry.snapshot()[0].display_name(), "Updated name",);

        // The advertisement fingerprint is untrusted.
        // Separate service records must not be merged
        // merely because they claim the same identity.
        let other = test_peer("Other._hypertransfer._tcp.local.", "Other", &local, &remote);

        registry.upsert(other).unwrap();

        assert_eq!(registry.len(), 2);

        assert!(registry
            .remove("REMOTE._hypertransfer._tcp.local.")
            .is_some());

        registry.clear();

        assert!(registry.is_empty());
    }

    // TEST 8: Enforce maximum discovered peer count.
    #[test]
    fn registry_enforces_peer_limit() {
        let local = LocalDevice::new("Local").unwrap();

        let remote = LocalDevice::new("Remote").unwrap();

        let mut registry = PeerRegistry::new();

        for index in 0..MAX_DISCOVERED_PEERS {
            let service_name = format!("peer-{}._hypertransfer._tcp.local.", index,);

            let peer = test_peer(&service_name, "Remote", &local, &remote);

            registry.upsert(peer).unwrap();
        }

        assert_eq!(registry.len(), MAX_DISCOVERED_PEERS,);

        let extra = test_peer(
            "extra._hypertransfer._tcp.local.",
            "Extra device",
            &local,
            &remote,
        );

        assert!(matches!(
            registry.upsert(extra),
            Err(DiscoveryError::PeerLimitReached)
        ));
    }
}
