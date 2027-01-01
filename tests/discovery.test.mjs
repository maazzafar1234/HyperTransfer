import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import bridgeApi from "../frontend/native-bridge.js";

const { createBridge } = bridgeApi;

// ============================================================
// MOCK DEVICE DATA
// ============================================================

const localFingerprint = "ab".repeat(32);
const senderFingerprint = "cd".repeat(32);
const receiverFingerprint = "ef".repeat(32);

const localDevice = {
    name: "HyperTransfer MacBook",
    fingerprint: localFingerprint,
    protocolVersion: 1
};

const localInterfaces = [
    {
        name: "en0",
        address: "192.168.1.10",
        netmask: "255.255.255.0",
        prefixLength: 24
    }
];

const nearbyDevices = [
    {
        serviceName: "hypertransfer-test.local.",
        displayName: "HyperTransfer Receiver",
        advertisedFingerprint: receiverFingerprint,
        protocolVersion: 1,
        endpoints: [
            "192.168.1.20:50000"
        ]
    }
];

// ============================================================
// MOCK TAURI BRIDGE
// ============================================================

function createMockBridge(responses = {}) {
    const calls = [];

    const bridge = createBridge({
        core: {
            invoke: async (command, args) => {
                calls.push({
                    command,
                    args
                });

                return responses[command] ?? null;
            }
        }
    });

    return {
        bridge,
        calls
    };
}

// ============================================================
// TEST 1: BROWSER PREVIEW FALLBACK
// ============================================================

test(
    "offline discovery requires the native desktop bridge",
    () => {
        assert.equal(
            createBridge(undefined),
            null
        );

        assert.equal(
            createBridge({}),
            null
        );

        assert.equal(
            createBridge({
                core: {}
            }),
            null
        );
    }
);

// ============================================================
// TEST 2: LOCAL DEVICE IDENTITY
// ============================================================

test(
    "retrieves local device identity through Rust",
    async () => {
        const { bridge, calls } =
            createMockBridge({
                get_local_device: localDevice
            });

        const result =
            await bridge.getLocalDevice();

        assert.deepEqual(
            result,
            localDevice
        );

        assert.deepEqual(calls, [
            {
                command: "get_local_device",
                args: undefined
            }
        ]);
    }
);

// ============================================================
// TEST 3: LOCAL NETWORK DISCOVERY
// ============================================================

test(
    "retrieves network interfaces and nearby devices",
    async () => {
        const { bridge, calls } =
            createMockBridge({
                get_local_interfaces: localInterfaces,
                scan_nearby_devices: nearbyDevices
            });

        const interfaces =
            await bridge.getLocalInterfaces();

        const devices =
            await bridge.scanNearbyDevices();

        assert.deepEqual(
            interfaces,
            localInterfaces
        );

        assert.deepEqual(
            devices,
            nearbyDevices
        );

        assert.equal(
            interfaces[0].address,
            "192.168.1.10"
        );

        assert.equal(
            devices[0].endpoints[0],
            "192.168.1.20:50000"
        );

        assert.deepEqual(
            calls.map(call => call.command),
            [
                "get_local_interfaces",
                "scan_nearby_devices"
            ]
        );
    }
);

// ============================================================
// TEST 4: START SECURE OFFLINE RECEIVER
// ============================================================

test(
    "starts the receiver with the selected address and expected fingerprint",
    async () => {
        const status = {
            phase: "listening",
            endpoint: "192.168.1.10:50001",
            advertising: true,
            warning: null,
            receipt: null,
            error: null
        };

        const { bridge, calls } =
            createMockBridge({
                start_offline_receiver: status
            });

        const result =
            await bridge.startOfflineReceiver(
                "192.168.1.10",
                senderFingerprint
            );

        assert.deepEqual(
            result,
            status
        );

        assert.deepEqual(calls, [
            {
                command: "start_offline_receiver",
                args: {
                    bindAddress: "192.168.1.10",
                    expectedPeerFingerprint:
                        senderFingerprint
                }
            }
        ]);
    }
);

// ============================================================
// TEST 5: RECEIVER STATUS AND CANCELLATION
// ============================================================

test(
    "retrieves receiver status and invokes cancellation",
    async () => {
        const status = {
            phase: "listening",
            endpoint: "192.168.1.10:50001",
            advertising: true,
            warning: null,
            receipt: null,
            error: null
        };

        const { bridge, calls } =
            createMockBridge({
                get_offline_receiver_status: status,
                cancel_offline_receiver: null
            });

        const result =
            await bridge.getOfflineReceiverStatus();

        assert.equal(
            result.phase,
            "listening"
        );

        await bridge.cancelOfflineReceiver();

        assert.deepEqual(
            calls.map(call => call.command),
            [
                "get_offline_receiver_status",
                "cancel_offline_receiver"
            ]
        );
    }
);

// ============================================================
// TEST 6: AUTHENTICATED OUTBOUND PAIRING
// ============================================================

test(
    "passes the independently supplied fingerprint to the Rust pairing command",
    async () => {
        const receipt = {
            peerEndpoint: "192.168.1.20:50000",
            peerFingerprint: senderFingerprint
        };

        const { bridge, calls } =
            createMockBridge({
                scan_nearby_devices: nearbyDevices,
                pair_offline_device: receipt
            });

        await bridge.scanNearbyDevices();

        const result =
            await bridge.pairOfflineDevice(
                "192.168.1.20:50000",
                senderFingerprint
            );

        assert.deepEqual(
            result,
            receipt
        );

        assert.deepEqual(calls[1], {
            command: "pair_offline_device",
            args: {
                endpoint: "192.168.1.20:50000",
                expectedPeerFingerprint:
                    senderFingerprint
            }
        });

        // Discovery advertisements are not trusted
        // automatically as verified device identities.

        assert.notEqual(
            calls[1].args.expectedPeerFingerprint,
            nearbyDevices[0].advertisedFingerprint
        );
    }
);

// ============================================================
// TEST 7: RUST ERROR PROPAGATION
// ============================================================

test(
    "pairing errors are propagated to the frontend",
    async () => {
        const bridge = createBridge({
            core: {
                invoke: async () => {
                    throw new Error(
                        "Peer fingerprint mismatch"
                    );
                }
            }
        });

        await assert.rejects(
            () => bridge.pairOfflineDevice(
                "192.168.1.20:50000",
                receiverFingerprint
            ),

            /fingerprint mismatch/
        );
    }
);

// ============================================================
// TEST 8: HTML INTEGRATION
// ============================================================

test(
    "the offline interface contains all required unique controls",
    () => {
        const html = readFileSync(
            new URL(
                "../frontend/index.html",
                import.meta.url
            ),
            "utf8"
        );

        const requiredIds = [
            "localDeviceName",
            "offlineRecipients",
            "deviceList",
            "refreshDevices",
            "senderFingerprint",
            "copySenderFingerprint",
            "peerEndpoint",
            "peerFingerprint",
            "offlinePairBtn",
            "offlinePairStatus",
            "receiveOnlineControls",
            "receiveOfflineControls",
            "localFingerprint",
            "copyFingerprint",
            "receiveInterface",
            "receiverPeerFingerprint",
            "startReceiver",
            "cancelReceiver",
            "receiverEndpoint",
            "copyEndpoint",
            "receiverStatus"
        ];

        const ids = [
            ...html.matchAll(
                /\bid=["']([^"']+)["']/g
            )
        ].map(match => match[1]);

        for (const id of requiredIds) {
            assert.ok(
                ids.includes(id),
                `Missing HTML element: ${id}`
            );
        }

        assert.equal(
            new Set(ids).size,
            ids.length,
            "Duplicate HTML element IDs detected"
        );
    }
);

// ============================================================
// TEST 9: TAURI COMMAND REGISTRATION
// ============================================================

test(
    "all offline discovery commands are registered in lib.rs",
    () => {
        const source = readFileSync(
            new URL(
                "../src-tauri/src/lib.rs",
                import.meta.url
            ),
            "utf8"
        );

        const commands = [
            "get_local_device",
            "get_local_interfaces",
            "scan_nearby_devices",
            "start_offline_receiver",
            "get_offline_receiver_status",
            "cancel_offline_receiver",
            "pair_offline_device"
        ];

        for (const command of commands) {
            assert.match(
                source,
                new RegExp(
                    `commands::${command}\\b`
                ),

                `Missing Tauri command: ${command}`
            );
        }
    }
);