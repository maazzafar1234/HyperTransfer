(function (root) {
    "use strict";

    // Maximum unsigned 64-bit integer
    const U64_MAX = (1n << 64n) - 1n;

    // Convert byte strings into precise BigInt values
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

    // Process metadata received from Rust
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
            // Validate file metadata
            if (
                typeof file.name !== "string" ||
                typeof file.displayPath !== "string"
            ) {
                throw new Error("Invalid native file metadata");
            }

            // Calculate total size accurately
            sum += parseBytes(file.sizeBytes);

            if (sum > U64_MAX) {
                throw new Error(
                    "Combined native byte count overflow"
                );
            }
        }

        // Verify Rust and JavaScript byte counts match
        if (sum !== parseBytes(selection.totalBytes)) {
            throw new Error("Native metadata total mismatch");
        }

        return {
            name:
                selection.files.length === 1
                    ? selection.files[0].name
                    : selection.files.length + " selected files",

            // Approximate GB value for UI calculations
            gb: Number(sum) / 1e9,

            // Preserve exact bytes
            totalBytes: sum.toString(),

            count: selection.files.length,

            files: selection.files
        };
    }

    // Create the JavaScript-to-Rust bridge
    function createBridge(tauri) {
        // Browser preview fallback
        if (typeof tauri?.core?.invoke !== "function") {
            return null;
        }

        // Execute a registered Rust command
        const invoke = (command) => {
            return tauri.core.invoke(command);
        };

        return {
            // Retrieve application information
            appInfo: () => invoke("app_info"),

            // Open the native file picker
            pick: () => invoke("pick_native_files"),

            // Retrieve selected file metadata
            getSelection: () =>
                invoke("get_native_selection"),

            // Clear selected files
            clear: () =>
                invoke("clear_native_selection"),

            // Listen for native drag-and-drop events
            listen: (handler) =>
                tauri.event.listen(
                    "native-file-selection",
                    (event) => handler(event.payload)
                )
        };
    }

    const api = {
        createBridge,
        summarizeSelection
    };

    // Support both Node.js testing and desktop execution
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