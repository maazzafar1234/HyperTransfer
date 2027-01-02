
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import bridgeApi from "../frontend/native-bridge.js";

const { createBridge } = bridgeApi;

// ============================================================
// MOCK TRANSFER DATA
// ============================================================

const senderFingerprint = "ab".repeat(32);
const receiverFingerprint = "cd".repeat(32);

const receiverEndpoint = "192.168.1.20:50000";
const receiverAddress = "192.168.1.20";

const jobId = "550e8400-e29b-41d4-a716-446655440000";

const destination = {
    displayPath: "/Users/test/Downloads/HyperTransfer"
};

const transferStatus = {
    jobId,
    running: true,
    listenerEndpoint: null,
    peerEndpoint: receiverEndpoint,
    advertising: false,
    warning: null,

    progress: {
        direction: "send",
        phase: "transferring",
        totalBytes: "1000000000000",
        transferredBytes: "500000000000",
        currentFile: "archive.bin",
        currentFileBytes: "500000000000",
        currentFileTotal: "1000000000000",
        totalFiles: 1,
        completedFiles: 0,
        percentage: 50,
        bytesPerSecond: 125000000,
        mbPerSecond: 125,
        mbps: 1000,
        elapsedSeconds: 4000,
        etaSeconds: 4000,
        targetSeconds: 900,
        estimatedWithinTarget: false,
        targetExceeded: true,
        targetMet: false,
        cancelRequested: false,
        error: null
    }
};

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

                const response = responses[command];

                if (response instanceof Error) {
                    throw response;
                }

                return response ?? null;
            }
        }
    });

    return {
        bridge,
        calls
    };
}

// ============================================================
// TEST 1: NATIVE BRIDGE REQUIREMENT
// ============================================================

test(
    "real offline transfer requires the native Tauri bridge",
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
// TEST 2: RECEIVE DIRECTORY MANAGEMENT
// ============================================================

test(
    "selects, retrieves and clears the native receive directory",
    async () => {

        const { bridge, calls } = createMockBridge({

            pick_receive_directory: destination,

            get_receive_directory: destination,

            clear_receive_directory: null
        });

        const selected =
            await bridge.pickReceiveDirectory();

        assert.deepEqual(
            selected,
            destination
        );

        const current =
            await bridge.getReceiveDirectory();

        assert.deepEqual(
            current,
            destination
        );

        await bridge.clearReceiveDirectory();

        assert.deepEqual(calls, [

            {
                command: "pick_receive_directory",
                args: undefined
            },

            {
                command: "get_receive_directory",
                args: undefined
            },

            {
                command: "clear_receive_directory",
                args: undefined
            }

        ]);
    }
);

// ============================================================
// TEST 3: START FILE SENDER
// ============================================================

test(
    "starts the sender with the receiver address and expected fingerprint",
    async () => {

        const { bridge, calls } = createMockBridge({

            start_file_sender: transferStatus
        });

        const result = await bridge.startFileSender(

            receiverEndpoint,

            receiverFingerprint
        );

        assert.deepEqual(
            result,
            transferStatus
        );

        assert.deepEqual(calls, [

            {
                command: "start_file_sender",

                args: {
                    endpoint: receiverEndpoint,

                    expectedPeerFingerprint:
                        receiverFingerprint
                }
            }

        ]);

        // Selected file paths remain managed by Rust.

        assert.equal(
            Object.hasOwn(
                calls[0].args,
                "paths"
            ),
            false
        );
    }
);

// ============================================================
// TEST 4: START FILE RECEIVER
// ============================================================

test(
    "starts the receiver with its local address and expected sender fingerprint",
    async () => {

        const receiverStatus = {

            jobId,

            running: true,

            listenerEndpoint: receiverEndpoint,

            peerEndpoint: null,

            advertising: true,

            warning: null,

            progress: {
                direction: "receive",
                phase: "waiting"
            }
        };

        const { bridge, calls } = createMockBridge({

            start_file_receiver: receiverStatus
        });

        const result = await bridge.startFileReceiver(

            receiverAddress,

            senderFingerprint
        );

        assert.deepEqual(
            result,
            receiverStatus
        );

        assert.deepEqual(calls, [

            {
                command: "start_file_receiver",

                args: {
                    bindAddress: receiverAddress,

                    expectedPeerFingerprint:
                        senderFingerprint
                }
            }

        ]);

        // Destination paths must not be supplied
        // directly by the JavaScript frontend.

        assert.equal(
            Object.hasOwn(
                calls[0].args,
                "destinationPath"
            ),
            false
        );
    }
);

// ============================================================
// TEST 5: LIVE TRANSFER PROGRESS
// ============================================================

test(
    "retrieves transfer progress without changing native byte counts",
    async () => {

        const { bridge, calls } = createMockBridge({

            get_transfer_status: transferStatus
        });

        const status =
            await bridge.getTransferStatus();

        assert.equal(
            status.jobId,
            jobId
        );

        assert.equal(
            status.running,
            true
        );

        assert.equal(
            status.progress.phase,
            "transferring"
        );

        assert.equal(
            status.progress.totalBytes,
            "1000000000000"
        );

        assert.equal(
            status.progress.transferredBytes,
            "500000000000"
        );

        assert.equal(
            status.progress.percentage,
            50
        );

        assert.equal(
            status.progress.bytesPerSecond,
            125000000
        );

        assert.equal(
            status.progress.estimatedWithinTarget,
            false
        );

        assert.deepEqual(calls, [

            {
                command: "get_transfer_status",
                args: undefined
            }

        ]);
    }
);

// ============================================================
// TEST 6: EXACT LARGE FILE BYTE COUNTS
// ============================================================

test(
    "preserves byte counts above the JavaScript safe integer limit",
    async () => {

        const largeTransfer = {

            ...transferStatus,

            progress: {

                ...transferStatus.progress,

                totalBytes: "9007199254740993",

                transferredBytes: "9007199254740992"
            }
        };

        const { bridge } = createMockBridge({

            get_transfer_status: largeTransfer
        });

        const result =
            await bridge.getTransferStatus();

        assert.equal(
            typeof result.progress.totalBytes,
            "string"
        );

        assert.equal(
            result.progress.totalBytes,
            "9007199254740993"
        );

        const remaining =

            BigInt(result.progress.totalBytes) -

            BigInt(result.progress.transferredBytes);

        assert.equal(
            remaining,
            1n
        );
    }
);

// ============================================================
// TEST 7: TRANSFER CANCELLATION
// ============================================================

test(
    "cancellation targets the correct transfer job",
    async () => {

        const { bridge, calls } = createMockBridge({

            cancel_transfer: null
        });

        await bridge.cancelTransfer(jobId);

        assert.deepEqual(calls, [

            {
                command: "cancel_transfer",

                args: {
                    jobId
                }
            }

        ]);
    }
);

// ============================================================
// TEST 8: ERROR PROPAGATION
// ============================================================

test(
    "native transfer errors are propagated to the frontend",
    async () => {

        const { bridge } = createMockBridge({

            start_file_sender:

                new Error(
                    "Peer fingerprint mismatch"
                ),

            start_file_receiver:

                new Error(
                    "No destination directory selected"
                ),

            cancel_transfer:

                new Error(
                    "Transfer job not found"
                )
        });

        await assert.rejects(

            () => bridge.startFileSender(

                receiverEndpoint,

                receiverFingerprint
            ),

            /fingerprint mismatch/
        );

        await assert.rejects(

            () => bridge.startFileReceiver(

                receiverAddress,

                senderFingerprint
            ),

            /No destination directory selected/
        );

        await assert.rejects(

            () => bridge.cancelTransfer(jobId),

            /Transfer job not found/
        );
    }
);

// ============================================================
// TEST 9: HTML TRANSFER CONTROLS
// ============================================================

test(
    "the transfer interface contains all required unique controls",
    () => {

        const html = readFileSync(

            new URL(
                "../frontend/index.html",
                import.meta.url
            ),

            "utf8"
        );

        const requiredIds = [

            // Sender controls

            "startBtn",

            "cancelBtn",

            "pauseBtn",

            "transferCard",

            "progressText",

            "progressFill",

            "progressBytes",

            "transferSpeed",

            "elapsedLabel",

            "eta",

            "deadline",

            "transferHint",

            // Receiver controls

            "receiveOfflineControls",

            "receiveInterface",

            "receiverPeerFingerprint",

            "pickReceiveDirectory",

            "clearReceiveDirectory",

            "receiveDestinationPath",

            "startReceiver",

            "cancelReceiver",

            "receiverEndpoint",

            "receiverStatus",

            // Incoming transfer progress

            "receiveLiveProgress",

            "receiveProgressName",

            "receiveProgressText",

            "receiveProgressFill",

            "receiveProgressBytes",

            "receiveProgressSpeed",

            "receiveProgressEta",

            "receiveProgressElapsed",

            "receiveProgressTarget"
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
// TEST 10: TAURI COMMAND REGISTRATION
// ============================================================

test(
    "all offline transfer commands are registered in lib.rs",
    () => {

        const source = readFileSync(

            new URL(
                "../src-tauri/src/lib.rs",
                import.meta.url
            ),

            "utf8"
        );

        const requiredCommands = [

            "pick_receive_directory",

            "get_receive_directory",

            "clear_receive_directory",

            "start_file_sender",

            "start_file_receiver",

            "get_transfer_status",

            "cancel_transfer"
        ];

        const handler = source.match(
            /tauri::generate_handler!\s*\[([\s\S]*?)\]/
        );

        assert.ok(
            handler,
            "Tauri command handler is missing"
        );

        for (const command of requiredCommands) {

            assert.match(

                handler[1],

                new RegExp(
                    `commands::${command}\\b`
                ),

                `Missing Tauri command: ${command}`
            );
        }
    }
);
