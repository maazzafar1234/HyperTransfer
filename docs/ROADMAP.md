# HyperTransfer module roadmap

| Module | Branch | Deliverable | Acceptance check |
|---|---|---|---|
| 01 | module/01-foundation | Tauri project skeleton, exact approved UI, native command stub, docs | UI unchanged; static tests pass; native build on supported development machine |
| 02 | module/02-ui-native-bridge | Actual Tauri invocations and event/state wiring; native file picker and local file metadata | Selected files represented as paths/64-bit sizes; no real transmission yet |
| 03 | module/03-protocol-security | Versioned transfer manifests, pairing, authenticated encryption, safe path handling | Authenticated test sessions; reject unknown peers, invalid names and tampering |
| 04 | module/04-offline-discovery | Local mDNS discovery with manual address fallback and device confirmation | Two devices discover and pair on LAN with WAN disconnected |
| 05 | module/05-offline-transfer | Streaming sender and receiver, chunk framing, bounded buffers, progress, cancellation | Real bidirectional transfer, byte-exact hashes; bounded memory for large test files |
| 06 | module/06-resume-reliability | Durable partial files and checkpoints, reconnect, retransmission, final integrity | Forced interruption resumes without repeating verified chunks; corrupt content rejected |
| 07 | module/07-online-transfer | Authenticated direct P2P, NAT traversal/signaling and encrypted relay fallback | Two different networks transfer correctly at 100–150 Mbps or measured bottleneck |
| 08 | module/08-performance-optimization | Adaptive lossless compression, receiver-side dedup, parallel pipelines, throughput estimates | Compare optimized and baseline end-to-end throughput for compressible, incompressible and repeated data |
| 09 | module/09-history-settings | SQLite local history/settings, received-file selection, transfer notifications | Persist and recover state, expose real measured speed, distinguish predicted from actual |
| 10 | module/10-validation-release | Cross-platform tests, security review, benchmark report, Windows installer | Verified release build and benchmark results; explicitly report files that miss the 15-minute target |

Start each module after its dependencies are merged and tested. Keep module branches in the remote repository for review. The exact approved UI is a design constraint; replace simulation behavior incrementally without visual redesign unless requested.
