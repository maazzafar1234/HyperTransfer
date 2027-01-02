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
            throw new Error(
                "Invalid native byte count"
            );
        }

        const bytes = BigInt(value);

        if (bytes > U64_MAX) {
            throw new Error(
                "Native byte count overflow"
            );
        }

        return bytes;
    }

    // ========================================================
    // NATIVE FILE SELECTION METADATA
    // ========================================================

    function summarizeSelection(selection) {

        if (
            !selection ||
            !Array.isArray(selection.files) ||
            selection.files.length === 0
        ) {
            throw new Error(
                "No native files selected"
            );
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

            sum += parseBytes(
                file.sizeBytes
            );

            if (sum > U64_MAX) {
                throw new Error(
                    "Combined native byte count overflow"
                );
            }
        }

        // Validate the exact total received from Rust.
        if (
            sum !== parseBytes(
                selection.totalBytes
            )
        ) {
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

        // No native operations are available
        // when running the browser-only preview.
        if (
            typeof tauri?.core?.invoke !== "function"
        ) {
            return null;
        }

        // Execute registered Rust commands.
        const invoke = (command, args) => {

            if (args === undefined) {

                return tauri.core.invoke(
                    command
                );
            }

            return tauri.core.invoke(
                command,
                args
            );
        };

        return {

            // ================================================
            // APPLICATION INFORMATION
            // ================================================

            appInfo: () =>
                invoke("app_info"),

            // ================================================
            // MODULE 02: NATIVE FILE SELECTION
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

                    (event) => handler(
                        event.payload
                    )
                ),

            // ================================================
            // MODULE 04: LOCAL DEVICE IDENTITY
            // ================================================

            getLocalDevice: () =>
                invoke("get_local_device"),

            // ================================================
            // MODULE 04: NETWORK INTERFACES
            // ================================================

            getLocalInterfaces: () =>
                invoke("get_local_interfaces"),

            // ================================================
            // MODULE 04: NEARBY DEVICE DISCOVERY
            // ================================================

            scanNearbyDevices: () =>
                invoke("scan_nearby_devices"),

            // ================================================
            // MODULE 04: LEGACY OFFLINE PAIRING
            // ================================================

            startOfflineReceiver: (
                bindAddress,
                expectedPeerFingerprint
            ) =>

                invoke(
                    "start_offline_receiver",
                    {
                        bindAddress,
                        expectedPeerFingerprint
                    }
                ),

            getOfflineReceiverStatus: () =>

                invoke(
                    "get_offline_receiver_status"
                ),

            cancelOfflineReceiver: () =>

                invoke(
                    "cancel_offline_receiver"
                ),

            pairOfflineDevice: (
                endpoint,
                expectedPeerFingerprint
            ) =>

                invoke(
                    "pair_offline_device",
                    {
                        endpoint,
                        expectedPeerFingerprint
                    }
                ),

            // ================================================
            // MODULE 05: NATIVE DESTINATION SELECTION
            // ================================================

            // Opens the operating system's native
            // destination-folder picker.

            pickReceiveDirectory: () =>

                invoke(
                    "pick_receive_directory"
                ),

            // Retrieve the locally selected destination.
            getReceiveDirectory: () =>

                invoke(
                    "get_receive_directory"
                ),

            // Clear the current destination selection.
            clearReceiveDirectory: () =>

                invoke(
                    "clear_receive_directory"
                ),

            // ================================================
            // MODULE 05: START ACTUAL FILE SENDER
            // ================================================

            startFileSender: (
                endpoint,
                expectedPeerFingerprint
            ) =>

                invoke(
                    "start_file_sender",
                    {
                        endpoint,
                        expectedPeerFingerprint
                    }
                ),

            // ================================================
            // MODULE 05: START ACTUAL FILE RECEIVER
            // ================================================

            startFileReceiver: (
                bindAddress,
                expectedPeerFingerprint
            ) =>

                invoke(
                    "start_file_receiver",
                    {
                        bindAddress,
                        expectedPeerFingerprint
                    }
                ),

            // ================================================
            // MODULE 05: LIVE TRANSFER STATUS
            // ================================================

            getTransferStatus: () =>

                invoke(
                    "get_transfer_status"
                ),

            // ================================================
            // MODULE 05: CANCEL ACTIVE TRANSFER
            // ================================================

            cancelTransfer: (jobId) =>

                invoke(
                    "cancel_transfer",
                    {
                        jobId
                    }
                )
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