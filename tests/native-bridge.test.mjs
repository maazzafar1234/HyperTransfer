import { test } from "node:test";
import assert from "node:assert/strict";

import bridgeApi from "../frontend/native-bridge.js";

const {
    createBridge,
    summarizeSelection
} = bridgeApi;

// ==========================================
// TEST FILE METADATA
// ==========================================

const file = (name, sizeBytes) => ({
    name,
    displayPath: "C:/files/" + name,
    sizeBytes
});

// ==========================================
// TEST 1: LARGE FILE SIZE ACCURACY
// ==========================================

test(
    "native bytes are exact above the JavaScript safe-integer limit",
    () => {

        const result = summarizeSelection({
            files: [
                file("huge.bin", "9007199254740993"),
                file("empty.bin", "0")
            ],
            totalBytes: "9007199254740993"
        });

        assert.equal(
            result.totalBytes,
            "9007199254740993"
        );

        assert.equal(
            result.name,
            "2 selected files"
        );

        assert.equal(result.count, 2);

        assert.ok(
            Number.isFinite(result.gb)
        );
    }
);

// ==========================================
// TEST 2: FILE VALIDATION AND ERROR HANDLING
// ==========================================

test(
    "native metadata retains zero-length files and rejects mismatched totals",
    () => {

        // Validate empty files
        const emptyFile = summarizeSelection({
            files: [
                file("empty", "0")
            ],
            totalBytes: "0"
        });

        assert.equal(
            emptyFile.totalBytes,
            "0"
        );

        // Reject incorrect total file size
        assert.throws(() => {
            summarizeSelection({
                files: [
                    file("x", "1")
                ],
                totalBytes: "2"
            });
        }, /mismatch/);

        // Reject integer overflow
        assert.throws(() => {
            summarizeSelection({
                files: [
                    file(
                        "x",
                        "18446744073709551616"
                    )
                ],
                totalBytes: "18446744073709551616"
            });
        }, /overflow/);

        // Reject negative file sizes
        assert.throws(() => {
            summarizeSelection({
                files: [
                    file("x", "-1")
                ],
                totalBytes: "-1"
            });
        }, /Invalid/);
    }
);

// ==========================================
// TEST 3: TAURI BRIDGE INTEGRATION
// ==========================================

test(
    "browser preview falls back, and desktop calls only named Tauri commands",
    async () => {

        // Browser mode must work without Tauri
        assert.equal(
            createBridge(undefined),
            null
        );

        const calls = [];

        let callback;

        // Mock the Tauri API
        const native = createBridge({

            core: {

                invoke: async command => {

                    calls.push(command);

                    return null;
                }
            },

            event: {

                listen: async (name, handler) => {

                    assert.equal(
                        name,
                        "native-file-selection"
                    );

                    callback = handler;

                    return () => {};
                }
            }
        });

        // Test all supported backend commands
        await native.appInfo();

        await native.pick();

        await native.getSelection();

        await native.clear();

        // Verify correct command names
        assert.deepEqual(calls, [

            "app_info",

            "pick_native_files",

            "get_native_selection",

            "clear_native_selection"

        ]);

        // Test native event handling
        let received;

        await native.listen(event => {
            received = event;
        });

        // Simulate native backend event
        callback({

            payload: {

                selection: null,

                error: "example"

            }
        });

        // Verify the received error
        assert.equal(
            received.error,
            "example"
        );
    }
);