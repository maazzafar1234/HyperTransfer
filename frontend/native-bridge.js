(function (root) {
    "use strict";

    // ========================================================
    // BYTE ACCOUNTING
    // ========================================================

    const U64_MAX = (1n << 64n) - 1n;

    function parseBytes(value) {
        if (
            typeof value !== "string" ||
            !/^\d+$/.test(value)
        ) {
            throw new Error("Invalid native byte count");
        }

        const bytes = BigInt(value);

        if (bytes > U64_MAX) {
            throw new Error("Native byte count overflow");
        }

        return bytes;
    }

    // ========================================================
    // FILE SELECTION METADATA
    // ========================================================

    function summarizeSelection(selection) {
        if (
            !selection ||
            !Array.isArray(selection.files) ||
            selection.files.length === 0
        ) {
            throw new Error("No native files selected");
        }

        let sum = 0n;

        for (const file of selection.files) {
            if (
                typeof file.name !== "string" ||
                typeof file.displayPath !== "string"
            ) {
                throw new Error(
                    "Invalid native file metadata"
                );
            }

            sum += parseBytes(file.sizeBytes);

            if (sum > U64_MAX) {
                throw new Error(
                    "Combined native byte count overflow"
                );
            }
        }

        if (sum !== parseBytes(selection.totalBytes)) {
            throw new Error(
                "Native metadata total mismatch"
            );
        }

        return {
            name:
                selection.files.length === 1
                    ? selection.files[0].name
                    : selection.files.length +
                      " selected files",

            gb: Number(sum) / 1e9,

            totalBytes: sum.toString(),

            count: selection.files.length,

            files: selection.files
        };
    }

    // ========================================================
    // CREATE JAVASCRIPT-TO-RUST BRIDGE
    // ========================================================

    function createBridge(tauri) {

        // Browser preview fallback
        if (
            typeof tauri?.core?.invoke !== "function"
        ) {
            return null;
        }

        // Execute a registered Rust command
        const invoke = (command, args) => {
            if (args === undefined) {
                return tauri.core.invoke(command);
            }

            return tauri.core.invoke(command, args);
        };

        return {

            // ================================================
            // APPLICATION INFORMATION
            // ================================================

            appInfo: () =>
                invoke("app_info"),

            // ================================================
            // NATIVE FILE SELECTION
            // ================================================

            pick: () =>
                invoke("pick_native_files"),

            getSelection: () =>
                invoke("get_native_selection"),

            clear: () =>
                invoke("clear_native_selection"),

            // ================================================
            // NATIVE DRAG-AND-DROP EVENTS
            // ================================================

            listen: (handler) =>
                tauri.event.listen(
                    "native-file-selection",
                    (event) => handler(event.payload)
                ),

            // ================================================
            // LOCAL DEVICE IDENTITY
            // ================================================

            getLocalDevice: () =>
                invoke("get_local_device"),

            // ================================================
            // LOCAL NETWORK INTERFACES
            // ================================================

            getLocalInterfaces: () =>
                invoke("get_local_interfaces"),

            // ================================================
            // NEARBY DEVICE DISCOVERY
            // ================================================

            scanNearbyDevices: () =>
                invoke("scan_nearby_devices"),

            // ================================================
            // START OFFLINE RECEIVER
            // ================================================

            startOfflineReceiver: (
                bindAddress,
                expectedPeerFingerprint
            ) =>
                invoke("start_offline_receiver", {
                    bindAddress,
                    expectedPeerFingerprint
                }),

            // ================================================
            // RECEIVER STATUS
            // ================================================

            getOfflineReceiverStatus: () =>
                invoke(
                    "get_offline_receiver_status"
                ),

            // ================================================
            // CANCEL OFFLINE RECEIVER
            // ================================================

            cancelOfflineReceiver: () =>
                invoke("cancel_offline_receiver"),

            // ================================================
            // SECURE OUTBOUND PAIRING
            // ================================================

            pairOfflineDevice: (
                endpoint,
                expectedPeerFingerprint
            ) =>
                invoke("pair_offline_device", {
                    endpoint,
                    expectedPeerFingerprint
                })
        };
    }

    // ========================================================
    // PUBLIC BRIDGE API
    // ========================================================

    const api = {
        createBridge,
        summarizeSelection
    };

    // ========================================================
    // NODE.JS AND DESKTOP COMPATIBILITY
    // ========================================================

    if (
        typeof module === "object" &&
        module.exports
    ) {
        module.exports = api;
    } else {
        root.HyperTransferNative = api;
    }

})(
    typeof globalThis === "undefined"
        ? this
        : globalThis
);