# Architecture and performance design

The frontend is a local WebView, not a remote upload service. Tauri exposes a narrowly scoped Rust command/event boundary. The Rust modules will own the actual file descriptors, network connections and transfer state. In Module 01 they are intentionally documented placeholders, not fake implementations.

- **commands**: validates UI requests and emits sanitized transfer progress.
- **discovery**: finds local peers and later provides authenticated remote rendezvous.
- **protocol**: defines manifest/version and chunk framing; rejects malformed inputs.
- **security**: authenticated pairing, encrypted transport, receiver consent, path validation.
- **transfer**: bounded memory read/send/write pipeline; verifies final data before completion.
- **storage**: settings, history, manifests and restart checkpoints.
- **optimization**: adaptive data reduction and scheduling; measure benefit using actual latency.

Local connection: same LAN / direct Ethernet / supported Wi-Fi paths. Online connection: direct encrypted P2P where possible, relay only when necessary; no mandatory whole-file cloud upload. The concrete transport choice and dependencies will be validated in their respective modules.

Measure from Send confirmation to receiver verification and final saved-file acknowledgement, including connection setup, disk I/O and retries. Use byte counts (not metadata, sparse-file logical size or deduplication alone) to report physically transmitted data; report original logical size separately. Never claim the 15-minute target for arbitrary fresh data on a limited link.

Security baseline: do not expose local filesystem or shell plugins in this module, keep the WebView local, explicitly require receiver consent in later modules, and never commit tokens or private keys.
