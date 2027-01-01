"use strict";

const $ = id => document.getElementById(id);

const nativeBridge =
    window.HyperTransferNative.createBridge(window.__TAURI__);

// ============================================================
// APPLICATION STATE
// ============================================================

let selectingNative = false;
let scanBusy = false;
let pairBusy = false;
let receiverBusy = false;
let receiverTimer = null;
let pairGeneration = 0;

const onlinePeers = [
    {
        name: "Studio MacBook",
        type: "macOS",
        icon: "laptop",
        mode: "online",
        meta: "Remote peer · Demo"
    },
    {
        name: "Maaz's Android",
        type: "Android",
        icon: "phone",
        mode: "online",
        meta: "Remote peer · Demo"
    }
];

const state = {
    mode: "online",
    onlineSpeed: 125,
    offlineSpeed: 1000,
    efficiency: 90,
    file: null,
    selected: 0,
    paired: false,
    transfer: null,
    page: "overview",
    receiveMode: "online",
    receiveCode: "HT-4821",

    localDevice: null,
    interfaces: [],
    offlinePeers: [],
    offlineReceipt: null,

    receiver: {
        phase: "idle",
        endpoint: null,
        advertising: false,
        receipt: null,
        warning: null,
        error: null
    }
};

const history = [
    {
        name: "Design assets.zip",
        recipient: "Studio MacBook",
        mode: "Offline",
        size: "2.4 GB",
        status: "Sample"
    },
    {
        name: "Project documents",
        recipient: "Maaz's Android",
        mode: "Online",
        size: "860 MB",
        status: "Sample"
    }
];

// ============================================================
// DOM UTILITIES
// ============================================================

function setText(id, value) {
    const element = $(id);

    if (element) {
        element.textContent = value;
    }
}

function setHidden(id, hidden) {
    const element = $(id);

    if (element) {
        element.hidden = hidden;
    }
}

function setDisabled(id, disabled) {
    const element = $(id);

    if (element) {
        element.disabled = disabled;
    }
}

function bind(id, event, handler) {
    const element = $(id);

    if (element) {
        element.addEventListener(event, handler);
    }
}

function inputValue(id) {
    return $(id)?.value?.trim() || "";
}

function validFingerprint(value) {
    return /^[a-fA-F0-9]{64}$/.test(value);
}

// ============================================================
// ICONS
// ============================================================

const glyphs = {
    dashboard: '<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/>',

    send: '<path d="m22 2-7 20-4-9-9-4 20-7Z"/><path d="M22 2 11 13"/>',

    download: '<path d="M12 3v12m-5-5 5 5 5-5M4 16v4a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-4"/>',

    devices: '<rect x="3" y="4" width="14" height="11" rx="2"/><path d="M7 19h6m-3-4v4"/><rect x="16" y="10" width="5" height="10" rx="1"/>',

    laptop: '<rect x="4" y="4" width="16" height="12" rx="2"/><path d="M2 20h20l-2-4H4z"/>',

    history: '<path d="M3 12a9 9 0 1 1 2.6 6.4M3 4v8h8m1-5v5l3 2"/>',

    settings: '<circle cx="12" cy="12" r="3"/><path d="m10 3-1 3-2 .8-3-.7-2 3 2 2.2v2.4l-2 2.2 2 3 3-.7 2 .8 1 3h4l1-3 2-.8 3 .7 2-3-2-2.2v-2.4l2-2.2-2-3-3 .7-2-.8-1-3z"/>',

    info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-8h.01"/>',

    globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18m-9-9c5 5 5 13 0 18-5-5-7-13 0-18"/>',

    activity: '<path d="M2 12h5l3-8 4 16 3-8h5"/>',

    clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',

    wifi: '<path d="M3 8a14 14 0 0 1 18 0M6 12a9 9 0 0 1 12 0m-9 4a4 4 0 0 1 6 0m-3 4h.01"/>',

    upload: '<path d="M12 16V4m-5 5 5-5 5 5M4 16v4h16v-4"/>',

    file: '<path d="M6 3h8l5 5v13H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"/><path d="M14 3v6h5M8 13h7m-7 4h7"/>',

    x: '<path d="m6 6 12 12M18 6 6 18"/>',

    refresh: '<path d="M20 8a8 8 0 1 0 0 8m0-12v4h-4"/>',

    shield: '<path d="m12 22 6-4c3-3 3-7 3-13l-9-3-9 3c0 6 0 10 3 13z"/><path d="m8 12 3 3 5-6"/>',

    pause: '<path d="M9 5H6v14h3zM18 5h-3v14h3z"/>',

    play: '<path d="m7 5 13 7-13 7z"/>',

    copy: '<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V4H4v12h4"/>',

    phone: '<rect x="6" y="2" width="12" height="20" rx="2"/><path d="M11 18h2"/>',

    check: '<circle cx="12" cy="12" r="9"/><path d="m8 12 3 3 5-6"/>'
};

function icon(name) {
    return (
        '<svg viewBox="0 0 24 24" aria-hidden="true">' +
        (glyphs[name] || glyphs.file) +
        "</svg>"
    );
}

function paintIcons(root = document) {
    root.querySelectorAll("i[data-icon]").forEach(element => {
        element.innerHTML = icon(element.dataset.icon);
    });
}

function buttonLabel(id, iconName, text) {
    const button = $(id);

    if (!button) return;

    button.replaceChildren();

    const element = document.createElement("i");

    element.dataset.icon = iconName;

    button.append(
        element,
        document.createTextNode(" " + text)
    );

    paintIcons(button);
}

// ============================================================
// NOTIFICATIONS
// ============================================================

let toastTimer = null;

function toast(message) {
    $("toast").textContent = message;

    $("toast").classList.add("visible");

    clearTimeout(toastTimer);

    toastTimer = setTimeout(() => {
        $("toast").classList.remove("visible");
    }, 3200);
}

function offlineStatus(message) {
    setText("offlinePairStatus", message);
}

// ============================================================
// FILE SIZE AND TIME UTILITIES
// ============================================================

function humanTime(t) {
    if (!Number.isFinite(t)) return "—";

    t = Math.max(0, Math.ceil(t));

    if (t < 60) return t + "s";

    const d = Math.floor(t / 86400);
    const h = Math.floor(t % 86400 / 3600);
    const m = Math.floor(t % 3600 / 60);
    const s = t % 60;

    return [
        d ? d + "d" : "",
        h ? h + "h" : "",
        m ? m + "m" : "",
        !d && !h && s ? s + "s" : ""
    ].filter(Boolean).join(" ") || "0s";
}

function humanGB(gb) {
    if (gb >= 1000) {
        return (gb / 1000).toLocaleString(undefined, {
            maximumFractionDigits: 2
        }) + " TB";
    }

    if (gb < 0.001) {
        return (gb * 1000000).toLocaleString(undefined, {
            maximumFractionDigits: 1
        }) + " KB";
    }

    if (gb < 1) {
        return (gb * 1000).toLocaleString(undefined, {
            maximumFractionDigits: 1
        }) + " MB";
    }

    return gb.toLocaleString(undefined, {
        maximumFractionDigits: 2
    }) + " GB";
}

const speed = () =>
    state.mode === "online"
        ? state.onlineSpeed
        : state.offlineSpeed;

const effective = () =>
    speed() * state.efficiency / 100;

const available = () =>
    state.mode === "online"
        ? onlinePeers
        : state.offlinePeers;

// ============================================================
// LOCAL DEVICE IDENTITY
// ============================================================

async function loadLocalDevice() {
    if (!nativeBridge) {
        setText("localFingerprint", "Desktop app required");
        setText("senderFingerprint", "Desktop app required");

        return null;
    }

    try {
        if (!state.localDevice) {
            state.localDevice =
                await nativeBridge.getLocalDevice();
        }

        const device = state.localDevice;

        setText("localDeviceName", device.name);
        setText("localFingerprint", device.fingerprint);
        setText("senderFingerprint", device.fingerprint);

        setDisabled("copyFingerprint", false);
        setDisabled("copySenderFingerprint", false);

        return device;

    } catch (error) {
        toast(
            "Could not retrieve device identity: " +
            String(error)
        );

        return null;
    }
}

async function copyText(value, label) {
    if (!value) {
        toast(label + " is not available.");
        return;
    }

    try {
        await navigator.clipboard.writeText(value);

        toast(label + " copied.");
    } catch {
        toast(
            "Clipboard unavailable. Copy the displayed value manually."
        );
    }
}

// ============================================================
// LOCAL NETWORK INTERFACES
// ============================================================

async function loadLocalInterfaces() {
    const select = $("receiveInterface");

    if (!nativeBridge || !select) return;

    if (receiverBusy || state.receiver.phase === "listening") {
        return;
    }

    try {
        state.interfaces =
            await nativeBridge.getLocalInterfaces();

        const previous = select.value;

        select.replaceChildren();

        const placeholder =
            document.createElement("option");

        placeholder.value = "";
        placeholder.textContent =
            "Select a network interface";

        select.append(placeholder);

        const seen = new Set();

        for (const item of state.interfaces) {
            if (seen.has(item.address)) continue;

            seen.add(item.address);

            const option =
                document.createElement("option");

            option.value = item.address;

            option.textContent =
                item.name + " · " + item.address;

            select.append(option);
        }

        if (seen.has(previous)) {
            select.value = previous;
        } else if (seen.size === 1) {
            select.value = [...seen][0];
        }

        if (seen.size === 0) {
            setText(
                "receiverStatus",
                "No supported local network interface found."
            );
        }

    } catch (error) {
        toast(
            "Network detection failed: " +
            String(error)
        );
    }

    updateReceiverControls();
}

// ============================================================
// NEARBY DEVICE DISCOVERY
// ============================================================

async function scanNearbyDevices() {
    if (scanBusy) return;

    if (!nativeBridge) {
        offlineStatus(
            "Open the HyperTransfer desktop app for real discovery."
        );

        toast("Desktop application required.");

        return;
    }

    scanBusy = true;

    setDisabled("refreshDevices", true);
    setDisabled("discoverAll", true);

    toast("Searching for nearby HyperTransfer devices...");

    try {
        const records =
            await nativeBridge.scanNearbyDevices();

        state.offlinePeers = records.map(record => ({
            name: record.displayName,
            type: "HyperTransfer device",
            icon: "laptop",
            mode: "offline",
            meta: "Local network · Unverified",
            serviceName: record.serviceName,
            endpoints: Array.isArray(record.endpoints)
                ? record.endpoints
                : [],
            protocolVersion: record.protocolVersion
        }));

        if (state.mode === "offline") {
            state.selected = -1;

            renderPeers();
        }

        renderAllDevices();

        toast(
            state.offlinePeers.length === 0
                ? "No nearby receivers found. Try manual IP pairing."
                : state.offlinePeers.length +
                  " nearby device(s) discovered."
        );

    } catch (error) {
        state.offlinePeers = [];

        if (state.mode === "offline") {
            state.selected = -1;
            renderPeers();
        }

        renderAllDevices();

        toast(
            "Device discovery failed: " +
            String(error)
        );

    } finally {
        scanBusy = false;

        setDisabled("refreshDevices", false);
        setDisabled("discoverAll", false);
    }
}

// ============================================================
// DEVICE SELECTION
// ============================================================

function invalidateOfflinePairing() {
    pairGeneration += 1;

    state.offlineReceipt = null;

    setText("offlinePairBtn", "Pair securely");

    offlineStatus(
        "Verify the receiver's fingerprint independently before pairing."
    );
}

function selectPeer(peer, index) {
    state.selected = index;

    if (state.mode === "offline") {
        invalidateOfflinePairing();

        if ($("peerEndpoint")) {
            $("peerEndpoint").value =
                peer.endpoints[0] || "";
        }

        if ($("peerFingerprint")) {
            $("peerFingerprint").value = "";
        }

        offlineStatus(
            "Device discovered. Enter its independently verified fingerprint."
        );

    } else {
        state.paired = false;

        setText("pairBtn", "Pair");
    }

    renderPeers();
    updateEstimate();
}

function renderPeers() {
    const list = $("deviceList");

    list.replaceChildren();

    const devices = available();

    if (devices.length === 0) {
        const message = document.createElement("p");

        message.className = "tiny-note";

        message.textContent =
            nativeBridge
                ? "No receivers discovered. Refresh or enter an IP address manually."
                : "Use the desktop app to discover nearby devices.";

        list.append(message);

        return;
    }

    devices.forEach((peer, index) => {
        const button =
            document.createElement("button");

        button.type = "button";

        button.className =
            "device-choice" +
            (state.selected === index ? " selected" : "");

        button.setAttribute(
            "aria-pressed",
            String(state.selected === index)
        );

        button.innerHTML = `
            <div class="device-icon">
                <i data-icon="${peer.icon}"></i>
            </div>
            <div class="device-info">
                <span class="device-name"></span>
                <span class="device-meta">
                    <span class="status-dot"></span>
                </span>
            </div>
            <span class="radio"></span>
        `;

        button.querySelector(".device-name")
            .textContent = peer.name;

        button.querySelector(".device-meta")
            .append(
                document.createTextNode(
                    peer.meta +
                    (
                        peer.endpoints?.length
                            ? " · " + peer.endpoints[0]
                            : ""
                    )
                )
            );

        button.onclick = () => selectPeer(peer, index);

        list.append(button);
    });

    paintIcons(list);
}

// ============================================================
// ONLINE AND OFFLINE MODES
// ============================================================

function setMode(mode) {
    state.mode = mode;

    state.selected = mode === "online" ? 0 : -1;

    state.paired = false;

    invalidateOfflinePairing();

    if ($("peerEndpoint")) {
        $("peerEndpoint").value = "";
    }

    if ($("peerFingerprint")) {
        $("peerFingerprint").value = "";
    }

    $("onlineBtn").classList.toggle(
        "selected",
        mode === "online"
    );

    $("offlineBtn").classList.toggle(
        "selected",
        mode === "offline"
    );

    $("onlineBtn").setAttribute(
        "aria-pressed",
        String(mode === "online")
    );

    $("offlineBtn").setAttribute(
        "aria-pressed",
        String(mode === "offline")
    );

    setHidden("onlineRecipients", mode !== "online");
    setHidden("offlineRecipients", mode !== "offline");

    setText(
        "recipientSub",
        mode === "online"
            ? "Connect to a remote demo device."
            : "Discover nearby devices without internet."
    );

    setText(
        "devicesTitle",
        mode === "online"
            ? "Available peers"
            : "Nearby devices"
    );

    setText(
        "transportLabel",
        mode === "online"
            ? "Direct P2P concept"
            : "Local TCP network"
    );

    setText(
        "metricMode",
        mode === "online" ? "Online" : "Offline"
    );

    $("metricModeSub").innerHTML =
        '<span class="status-dot"></span>' +
        (
            mode === "online"
                ? "Internet · Direct P2P concept"
                : "Local link · No internet"
        );

    const slider = $("bandwidthSlider");

    slider.min = 100;
    slider.max = mode === "online" ? 150 : 10000;
    slider.step = mode === "online" ? 5 : 50;
    slider.value = speed();

    setText("bandwidthMin", "100 Mbps");

    setText(
        "bandwidthMax",
        mode === "online"
            ? "150 Mbps"
            : "10,000 Mbps"
    );

    setText(
        "bandwidthRangeText",
        mode === "online"
            ? "100–150 Mbps"
            : "100–10,000 Mbps"
    );

    setText("pairBtn", "Pair");

    buttonLabel(
        "startBtn",
        "send",
        mode === "online"
            ? "Start demo transfer"
            : "File transfer not ready"
    );

    renderPeers();
    updateEstimate();
    updatePairControls();

    if (mode === "offline") {
        loadLocalDevice();

        scanNearbyDevices();
    }
}

// ============================================================
// SECURE OFFLINE PAIRING
// ============================================================

function updatePairControls() {
    setDisabled(
        "offlinePairBtn",
        !nativeBridge || pairBusy
    );

    setDisabled("peerEndpoint", pairBusy);
    setDisabled("peerFingerprint", pairBusy);
}

async function pairOfflineDevice() {
    if (pairBusy) return;

    if (!nativeBridge) {
        toast("Desktop application required.");
        return;
    }

    if (state.mode !== "offline") return;

    const endpoint = inputValue("peerEndpoint");

    const fingerprint =
        inputValue("peerFingerprint").toLowerCase();

    if (!endpoint) {
        toast("Enter the receiver's IP address and port.");

        $("peerEndpoint")?.focus();

        return;
    }

    if (!validFingerprint(fingerprint)) {
        toast("Enter a valid 64-character fingerprint.");

        $("peerFingerprint")?.focus();

        return;
    }

    const generation = ++pairGeneration;

    pairBusy = true;

    state.offlineReceipt = null;

    updatePairControls();

    setText("offlinePairBtn", "Pairing...");

    offlineStatus(
        "Authenticating the receiver..."
    );

    try {
        const receipt =
            await nativeBridge.pairOfflineDevice(
                endpoint,
                fingerprint
            );

        if (
            generation !== pairGeneration ||
            state.mode !== "offline"
        ) {
            return;
        }

        state.offlineReceipt = receipt;

        setText("offlinePairBtn", "Verified");

        offlineStatus(
            "Device authenticated successfully. " +
            "Pairing connection closed; file transfer is not enabled yet."
        );

        toast("Secure device pairing successful.");

    } catch (error) {
        if (generation !== pairGeneration) return;

        setText("offlinePairBtn", "Pair securely");

        offlineStatus(
            "Pairing failed: " + String(error)
        );

        toast("Could not authenticate the receiver.");

    } finally {
        pairBusy = false;

        updatePairControls();
    }
}

// ============================================================
// OFFLINE RECEIVER STATUS
// ============================================================

function updateReceiverControls() {
    const listening =
        state.receiver.phase === "listening";

    const busy = receiverBusy;

    setDisabled(
        "startReceiver",
        !nativeBridge ||
        busy ||
        listening ||
        !inputValue("receiveInterface")
    );

    setDisabled(
        "cancelReceiver",
        !nativeBridge || busy || !listening
    );

    setDisabled(
        "receiveInterface",
        !nativeBridge || busy || listening
    );

    setDisabled(
        "receiverPeerFingerprint",
        !nativeBridge || busy || listening
    );

    setDisabled(
        "copyEndpoint",
        !listening ||
        !state.receiver.endpoint
    );

    document
        .querySelectorAll(".receive-mode")
        .forEach(button => {
            button.disabled = busy || listening;
        });
}

function renderReceiverStatus() {
    const status = state.receiver;

    const messages = {
        idle: "Receiver is idle.",

        listening: status.advertising
            ? "Listening and visible to nearby devices."
            : "Listening. Share your IP address and port manually.",

        paired:
            "Device authenticated successfully. Connection closed.",

        failed:
            status.error || "Receiver pairing failed.",

        cancelled: "Receiver stopped."
    };

    let message =
        messages[status.phase] || "Unknown receiver state.";

    if (status.warning) {
        message += " " + status.warning;
    }

    setText("receiverStatus", message);

    setText(
        "receiverEndpoint",
        status.phase === "listening"
            ? status.endpoint || "—"
            : "—"
    );

    updateReceiverControls();
}

function scheduleReceiverPoll() {
    clearTimeout(receiverTimer);

    if (state.receiver.phase !== "listening") return;

    receiverTimer = setTimeout(
        refreshReceiverStatus,
        800
    );
}

async function refreshReceiverStatus() {
    if (!nativeBridge) return;

    if (receiverBusy) {
        scheduleReceiverPoll();
        return;
    }

    receiverBusy = true;

    try {
        const previousPhase = state.receiver.phase;

        state.receiver =
            await nativeBridge.getOfflineReceiverStatus();

        if (
            state.receiver.phase === "paired" &&
            previousPhase !== "paired"
        ) {
            toast("Sender authenticated successfully.");
        }

        renderReceiverStatus();

    } catch (error) {
        setText(
            "receiverStatus",
            "Could not retrieve receiver status: " +
            String(error)
        );

    } finally {
        receiverBusy = false;

        updateReceiverControls();

        scheduleReceiverPoll();
    }
}

// ============================================================
// START OFFLINE RECEIVER
// ============================================================

async function startOfflineReceiver() {
    if (
        receiverBusy ||
        state.receiver.phase === "listening"
    ) {
        return;
    }

    if (!nativeBridge) {
        toast("Desktop application required.");
        return;
    }

    const bindAddress =
        inputValue("receiveInterface");

    const fingerprint =
        inputValue("receiverPeerFingerprint")
            .toLowerCase();

    if (!bindAddress) {
        toast("Select a local network interface.");
        return;
    }

    if (!validFingerprint(fingerprint)) {
        toast("Enter the sender's valid device fingerprint.");

        $("receiverPeerFingerprint")?.focus();

        return;
    }

    receiverBusy = true;

    updateReceiverControls();

    setText(
        "receiverStatus",
        "Starting secure receiver..."
    );

    try {
        state.receiver =
            await nativeBridge.startOfflineReceiver(
                bindAddress,
                fingerprint
            );

        renderReceiverStatus();

        if (state.receiver.phase === "listening") {
            toast("Receiver is ready for secure pairing.");
        }

    } catch (error) {
        setText(
            "receiverStatus",
            "Could not start receiver: " +
            String(error)
        );

        toast("Receiver could not start.");

    } finally {
        receiverBusy = false;

        updateReceiverControls();

        scheduleReceiverPoll();
    }
}

// ============================================================
// CANCEL OFFLINE RECEIVER
// ============================================================

async function cancelOfflineReceiver() {
    if (!nativeBridge || receiverBusy) return;

    clearTimeout(receiverTimer);

    receiverBusy = true;

    updateReceiverControls();

    let failure = null;

    try {
        await nativeBridge.cancelOfflineReceiver();

        state.receiver =
            await nativeBridge.getOfflineReceiverStatus();

        renderReceiverStatus();

        toast(
            state.receiver.phase === "listening"
                ? "Receiver cancellation requested."
                : "Receiver is no longer listening."
        );

    } catch (error) {
        failure = String(error);

    } finally {
        receiverBusy = false;

        updateReceiverControls();

        scheduleReceiverPoll();

        if (failure) {
            toast("Could not cancel receiver: " + failure);
        }
    }
}

// ============================================================
// RECEIVE MODE
// ============================================================

function setReceiveMode(mode) {
    if (
        receiverBusy ||
        state.receiver.phase === "listening"
    ) {
        toast("Stop the receiver before switching modes.");
        return;
    }

    state.receiveMode = mode;

    document
        .querySelectorAll(".receive-mode")
        .forEach(button => {
            const selected =
                button.dataset.receive === mode;

            button.classList.toggle("selected", selected);

            button.setAttribute(
                "aria-pressed",
                String(selected)
            );
        });

    setHidden(
        "receiveOnlineControls",
        mode !== "online"
    );

    setHidden(
        "receiveOfflineControls",
        mode !== "offline"
    );

    if (mode === "offline") {
        loadLocalDevice();

        if (nativeBridge) {
            loadLocalInterfaces();

            refreshReceiverStatus();
        } else {
            setText(
                "receiverStatus",
                "Open the desktop app to receive offline connections."
            );
        }
    }

    updateReceiverControls();
}

// ============================================================
// TRANSFER TIME ESTIMATION
// ============================================================

function updateEstimate() {
    const bandwidth = speed();
    const effectiveSpeed = effective();

    $("metricBandwidth").innerHTML =
        bandwidth.toLocaleString() + " <em>Mbps</em>";

    setText(
        "bandwidthValue",
        bandwidth.toLocaleString()
    );

    setText(
        "effectiveLabel",
        (effectiveSpeed / 8).toFixed(2) + " MB/s"
    );

    setText(
        "capacityNote",
        "At " +
        state.efficiency +
        "% efficiency, up to " +
        humanGB(effectiveSpeed * 900 / 8000) +
        " in 15 minutes."
    );

    setText(
        "efficiencyValue",
        state.efficiency + "%"
    );

    if (!state.file) {
        setText("estimateTime", "Select a file");

        $("estimateTime").className = "";

        setText(
            "estimateNote",
            "Based on assumed effective speed"
        );

    } else {
        const estimatedSeconds =
            state.file.gb * 8000 / effectiveSpeed;

        setText(
            "estimateTime",
            humanTime(estimatedSeconds)
        );

        $("estimateTime").className =
            estimatedSeconds <= 900
                ? "good"
                : "warn";

        setText(
            "estimateNote",
            estimatedSeconds <= 900
                ? "Within 15-minute target (model)"
                : "Exceeds 15-minute target (model)"
        );
    }

    $("startBtn").disabled =
        state.mode === "offline" ||
        !state.file ||
        !!(
            state.transfer &&
            ["running", "paused"].includes(
                state.transfer.status
            )
        );
}

// ============================================================
// FILE SELECTION
// ============================================================

function selectFile(
    name,
    gb,
    count,
    sample,
    native = null
) {
    state.file = {
        name,
        gb,
        count,
        sample,
        native
    };

    $("fileRow").hidden = false;

    setText("fileName", name);

    setText(
        "fileSize",
        humanGB(gb) +
        (
            sample
                ? " · Sample file"
                : native
                    ? " · Native file metadata"
                    : " · Local metadata only"
        )
    );

    $("fileSize").title =
        native ? native.totalBytes + " bytes" : "";

    $("fileName").title =
        native
            ? native.files
                .map(file => file.displayPath)
                .join("\n")
            : "";

    document.querySelectorAll(".chip").forEach(chip => {
        chip.classList.toggle(
            "selected",
            sample && Number(chip.dataset.demo) === gb
        );
    });

    updateEstimate();
}

function clearFile() {
    state.file = null;

    $("fileName").title = "";
    $("fileSize").title = "";
    $("fileInput").value = "";
    $("fileRow").hidden = true;

    document.querySelectorAll(".chip").forEach(chip => {
        chip.classList.remove("selected");
    });

    updateEstimate();
}

function fileList(files) {
    if (!files.length) return;

    const selectedFiles = Array.from(files);

    selectFile(
        selectedFiles.length === 1
            ? selectedFiles[0].name
            : selectedFiles.length + " selected files",

        selectedFiles.reduce(
            (total, file) => total + file.size,
            0
        ) / 1e9,

        selectedFiles.length,
        false
    );

    toast(
        "File metadata selected locally; no bytes uploaded."
    );
}

// ============================================================
// NATIVE FILE BRIDGE
// ============================================================

function displayNativeSelection(selection) {
    const summary =
        window.HyperTransferNative
            .summarizeSelection(selection);

    selectFile(
        summary.name,
        summary.gb,
        summary.count,
        false,
        summary
    );
}

async function chooseLocalFiles() {
    if (!nativeBridge) {
        $("fileInput").click();
        return;
    }

    if (selectingNative) return;

    selectingNative = true;

    setDisabled("chooseFiles", true);

    try {
        const result =
            await nativeBridge.pick();

        if (result) {
            displayNativeSelection(result);

            toast(
                "Native file metadata selected. No bytes transmitted."
            );
        }

    } catch (error) {
        toast(
            "Could not select files: " +
            String(error)
        );

    } finally {
        selectingNative = false;

        setDisabled("chooseFiles", false);
    }
}

async function clearNativeFile() {
    if (nativeBridge) {
        try {
            await nativeBridge.clear();

        } catch (error) {
            toast(
                "Could not clear native selection: " +
                String(error)
            );

            return false;
        }
    }

    clearFile();

    return true;
}

// ============================================================
// FILE EVENTS
// ============================================================

$("chooseFiles").onclick = event => {
    event.stopPropagation();

    chooseLocalFiles();
};

$("dropzone").onclick = event => {
    if (event.target !== $("fileInput")) {
        chooseLocalFiles();
    }
};

$("dropzone").onkeydown = event => {
    if (
        event.target === $("dropzone") &&
        (event.key === "Enter" || event.key === " ")
    ) {
        event.preventDefault();

        chooseLocalFiles();
    }
};

$("fileInput").onchange = event => {
    if (!nativeBridge) {
        fileList(event.target.files);
    }
};

$("dropzone").ondragover = event => {
    event.preventDefault();

    $("dropzone").classList.add("drag-over");
};

$("dropzone").ondragleave = () => {
    $("dropzone").classList.remove("drag-over");
};

$("dropzone").ondrop = event => {
    event.preventDefault();

    $("dropzone").classList.remove("drag-over");

    if (!nativeBridge) {
        fileList(event.dataTransfer.files);
    }
};

document.querySelectorAll(".chip").forEach(button => {
    button.onclick = async () => {
        if (selectingNative) return;

        if (!await clearNativeFile()) return;

        const gb = Number(button.dataset.demo);

        selectFile(
            gb === 4.8
                ? "Project archive.zip"
                : gb === 100
                    ? "Media collection"
                    : gb === 500
                        ? "Production backup"
                        : "Large dataset",
            gb,
            1,
            true
        );
    };
});

$("clearFile").onclick = () => {
    if (!selectingNative) {
        clearNativeFile();
    }
};

// ============================================================
// MODE AND BANDWIDTH EVENTS
// ============================================================

$("onlineBtn").onclick = () => setMode("online");

$("offlineBtn").onclick = () => setMode("offline");

$("bandwidthSlider").oninput = event => {
    if (state.mode === "online") {
        state.onlineSpeed =
            Number(event.target.value);
    } else {
        state.offlineSpeed =
            Number(event.target.value);
    }

    updateEstimate();
};

$("efficiency").oninput = event => {
    state.efficiency =
        Number(event.target.value);

    updateEstimate();
};

// ============================================================
// ONLINE DEMO PAIRING
// ============================================================

$("pairBtn").onclick = () => {
    if (
        $("pairCode").value.trim().toUpperCase() ===
        state.receiveCode
    ) {
        state.paired = true;

        setText("pairBtn", "Paired");

        toast("Demo pairing successful.");

    } else {
        toast(
            "Enter the demo code: " +
            state.receiveCode
        );
    }
};

$("pairCode").oninput = () => {
    state.paired = false;

    setText("pairBtn", "Pair");
};

// ============================================================
// DISCOVERY AND PAIRING EVENTS
// ============================================================

$("refreshDevices").onclick = () => {
    if (state.mode === "offline") {
        scanNearbyDevices();
    } else {
        renderPeers();

        toast("Demo peer list refreshed.");
    }
};

bind(
    "offlinePairBtn",
    "click",
    pairOfflineDevice
);

bind("peerEndpoint", "input", () => {
    state.selected = -1;

    invalidateOfflinePairing();

    renderPeers();
});

bind(
    "peerFingerprint",
    "input",
    invalidateOfflinePairing
);

bind(
    "startReceiver",
    "click",
    startOfflineReceiver
);

bind(
    "cancelReceiver",
    "click",
    cancelOfflineReceiver
);

bind(
    "receiveInterface",
    "change",
    updateReceiverControls
);

bind("copyFingerprint", "click", () => {
    copyText(
        state.localDevice?.fingerprint,
        "Device fingerprint"
    );
});

bind("copySenderFingerprint", "click", () => {
    copyText(
        state.localDevice?.fingerprint,
        "Device fingerprint"
    );
});

bind("copyEndpoint", "click", () => {
    if (state.receiver.phase === "listening") {
        copyText(
            state.receiver.endpoint,
            "Receiver address"
        );
    }
});

// ============================================================
// TRANSFER PROGRESS DISPLAY
// ============================================================

function renderTransfer() {
    const transfer = state.transfer;

    if (!transfer) return;

    $("emptyTransfer").hidden = true;
    $("transferCard").hidden = false;

    setText("activeName", transfer.name);

    setText(
        "activeMeta",
        humanGB(transfer.gb) +
        " · " + transfer.recipient +
        " · " + transfer.mode
    );

    setText(
        "transferStatus",
        {
            running: "Simulating",
            paused: "Paused",
            complete: "Demo complete",
            cancelled: "Cancelled"
        }[transfer.status]
    );

    $("transferStatus").className =
        "status-tag " +
        (
            transfer.status === "paused"
                ? "paused"
                : transfer.status === "cancelled"
                    ? "cancelled"
                    : ""
        );

    setText(
        "activeSubtitle",
        transfer.status === "complete"
            ? "Simulated transfer completed."
            : "End-to-end transfer simulation."
    );

    $("progressFill").style.width =
        transfer.progress * 100 + "%";

    setText(
        "progressText",
        Math.round(transfer.progress * 100) + "%"
    );

    setText(
        "progressBytes",
        humanGB(transfer.gb * transfer.progress) +
        " of " +
        humanGB(transfer.gb) +
        " simulated"
    );

    setText(
        "elapsedLabel",
        "Model elapsed: " +
        humanTime(
            transfer.estimate * transfer.progress
        )
    );

    setText(
        "transferSpeed",
        (transfer.eff / 8).toFixed(2) + " MB/s"
    );

    setText(
        "eta",
        transfer.status === "cancelled"
            ? "—"
            : humanTime(
                transfer.estimate *
                (1 - transfer.progress)
            )
    );

    setText(
        "deadline",
        transfer.estimate <= 900
            ? "Within target"
            : "Over target"
    );

    $("deadline").className =
        transfer.estimate <= 900
            ? "good"
            : "warn";

    buttonLabel(
        "pauseBtn",
        transfer.status === "paused"
            ? "play"
            : "pause",
        transfer.status === "paused"
            ? "Resume"
            : "Pause"
    );

    const active =
        ["running", "paused"].includes(
            transfer.status
        );

    setDisabled("pauseBtn", !active);
    setDisabled("cancelBtn", !active);

    updateEstimate();
}

// ============================================================
// ONLINE TRANSFER SIMULATION
// ============================================================

$("startBtn").onclick = () => {
    if (state.mode === "offline") {
        toast(
            "Offline file streaming is not implemented yet."
        );

        return;
    }

    if (!state.file) return;

    if (!state.paired) {
        toast("Pair the online demo receiver first.");

        $("pairCode").focus();

        return;
    }

    const recipient = available()[state.selected];

    if (!recipient) {
        toast("Select a recipient.");
        return;
    }

    state.transfer = {
        ...state.file,
        recipient: recipient.name,
        mode: "Online",
        eff: effective(),
        estimate: state.file.gb * 8000 / effective(),
        progress: 0,
        status: "running",
        last: performance.now()
    };

    renderTransfer();

    toast(
        "Demo transfer started. No real file bytes transmitted."
    );

    $("activityArea").scrollIntoView({
        behavior: "smooth",
        block: "nearest"
    });
};

// ============================================================
// TRANSFER CONTROLS
// ============================================================

$("pauseBtn").onclick = () => {
    const transfer = state.transfer;

    if (!transfer) return;

    if (transfer.status === "running") {
        transfer.status = "paused";

    } else if (transfer.status === "paused") {
        transfer.status = "running";
        transfer.last = performance.now();
    }

    renderTransfer();
};

$("cancelBtn").onclick = () => {
    if (!state.transfer) return;

    state.transfer.status = "cancelled";

    renderTransfer();

    toast("Demo transfer cancelled.");
};

// ============================================================
// SIMULATED TRANSFER TIMER
// ============================================================

setInterval(() => {
    const transfer = state.transfer;

    if (
        !transfer ||
        transfer.status !== "running"
    ) {
        return;
    }

    const now = performance.now();
    const elapsed = now - transfer.last;

    transfer.last = now;

    transfer.progress = Math.min(
        1,
        transfer.progress + elapsed / 17000
    );

    if (transfer.progress >= 1) {
        transfer.status = "complete";

        history.unshift({
            name: transfer.name,
            recipient: transfer.recipient,
            mode: transfer.mode,
            size: humanGB(transfer.gb),
            status: "Demo complete"
        });

        renderHistory();

        toast(
            "Simulation complete. No actual file transfer occurred."
        );
    }

    renderTransfer();

}, 120);

// ============================================================
// TRANSFER HISTORY
// ============================================================

function renderHistory() {
    const tbody = $("historyRows");

    tbody.replaceChildren();

    history
        .slice(0, state.page === "history" ? 100 : 4)
        .forEach(record => {
            const row = document.createElement("tr");

            const cells = [
                record.name,
                record.recipient,
                record.mode,
                record.size,
                record.status
            ];

            cells.forEach((value, index) => {
                const td = document.createElement("td");

                if (index === 0 || index === 4) {
                    const span =
                        document.createElement("span");

                    span.className =
                        index === 0
                            ? "table-file"
                            : "table-status";

                    span.innerHTML =
                        '<i data-icon="' +
                        (index === 0 ? "file" : "check") +
                        '"></i>';

                    span.append(
                        document.createTextNode(value)
                    );

                    td.append(span);

                } else {
                    td.textContent = value;

                    if (index === 2) {
                        td.className = "table-mode";
                    }
                }

                row.append(td);
            });

            tbody.append(row);
        });

    paintIcons(tbody);
}

// ============================================================
// ALL DEVICES PAGE
// ============================================================

function renderAllDevices() {
    const container = $("allDevices");

    container.replaceChildren();

    const devices = [
        ...onlinePeers,
        ...state.offlinePeers
    ];

    devices.forEach(peer => {
        const element =
            document.createElement("div");

        element.className = "device-choice";

        element.innerHTML = `
            <div class="device-icon">
                <i data-icon="${peer.icon}"></i>
            </div>
            <div class="device-info">
                <span class="device-name"></span>
                <span class="device-meta"></span>
            </div>
            <span class="status-tag"></span>
        `;

        element.querySelector(".device-name")
            .textContent = peer.name;

        element.querySelector(".device-meta")
            .textContent =
                peer.mode === "online"
                    ? peer.type + " · Online demo"
                    : peer.endpoints[0] ||
                      "Local network";

        element.querySelector(".status-tag")
            .textContent =
                peer.mode === "online"
                    ? "Demo"
                    : "Unverified";

        container.append(element);
    });

    paintIcons(container);
}

$("discoverAll").onclick = () => {
    scanNearbyDevices();
};

// ============================================================
// APPLICATION NAVIGATION
// ============================================================

const pages = {
    overview: [
        "Overview",
        "Transfer overview",
        "Move your files, find your devices, and keep track of every transfer."
    ],

    send: [
        "Send files",
        "Send files",
        "Choose files and select a recipient."
    ],

    receive: [
        "Receive files",
        "Receive files",
        "Authenticate another HyperTransfer device."
    ],

    devices: [
        "Devices",
        "Devices",
        "Discover nearby devices and explore online demo peers."
    ],

    history: [
        "Transfer history",
        "Transfer history",
        "Review your completed demo activity."
    ],

    settings: [
        "Settings",
        "Settings",
        "Customize the performance model."
    ]
};

function go(page) {
    if (!pages[page]) return;

    state.page = page;

    const [crumb, title, description] = pages[page];

    setText("crumb", crumb);

    document.querySelector("#heading h1").innerHTML =
        title +
        '<span class="heading-period">.</span>';

    document.querySelector("#heading p")
        .textContent = description;

    setHidden(
        "receiveShortcut",
        page !== "overview"
    );

    document.querySelectorAll(".nav").forEach(button => {
        const active =
            button.dataset.page === page;

        button.classList.toggle("active", active);

        if (active) {
            button.setAttribute("aria-current", "page");
        } else {
            button.removeAttribute("aria-current");
        }
    });

    setHidden("overviewArea", page !== "overview");

    setHidden(
        "sendArea",
        !["overview", "send"].includes(page)
    );

    setHidden(
        "activityArea",
        !["overview", "send"].includes(page)
    );

    setHidden(
        "historyArea",
        !["overview", "history"].includes(page)
    );

    setHidden("receiveArea", page !== "receive");
    setHidden("devicesArea", page !== "devices");
    setHidden("settingsArea", page !== "settings");
    setHidden("viewHistory", page === "history");

    renderHistory();

    if (page === "devices") {
        renderAllDevices();
    }

    if (
        page === "receive" &&
        state.receiveMode === "offline"
    ) {
        loadLocalDevice();

        if (state.receiver.phase !== "listening") {
            loadLocalInterfaces();
        }
    }

    window.scrollTo({
        top: 0,
        behavior: "smooth"
    });
}

document.querySelectorAll(".nav").forEach(button => {
    button.onclick = () => go(button.dataset.page);
});

$("receiveShortcut").onclick =
    () => go("receive");

$("viewHistory").onclick =
    () => go("history");

// ============================================================
// RECEIVE MODE EVENTS
// ============================================================

document
    .querySelectorAll(".receive-mode")
    .forEach(button => {
        button.onclick = () => {
            setReceiveMode(button.dataset.receive);
        };
    });

// ============================================================
// ONLINE DEMO RECEIVER CODE
// ============================================================

$("newCode").onclick = () => {
    state.receiveCode =
        "HT-" + Math.floor(
            1000 + Math.random() * 9000
        );

    setText("receiveCode", state.receiveCode);

    $("pairCode").value = state.receiveCode;

    state.paired = false;

    setText("pairBtn", "Pair");

    const note =
        $("onlineRecipients")
            .querySelector(".tiny-note");

    if (note) {
        note.textContent =
            "Demo code: " + state.receiveCode;
    }

    toast("New demo code created.");
};

$("copyCode").onclick = () => {
    copyText(
        state.receiveCode,
        "Demo pairing code"
    );
};

// ============================================================
// HELP MODAL
// ============================================================

function showModal(visible) {
    $("modal").hidden = !visible;

    if (visible) {
        $("closeModal").focus();
    } else {
        $("help").focus();
    }
}

$("help").onclick = () => showModal(true);

$("closeModal").onclick =
    $("closeModal2").onclick =
        () => showModal(false);

$("modal").onclick = event => {
    if (event.target === $("modal")) {
        showModal(false);
    }
};

document.addEventListener("keydown", event => {
    if (
        event.key === "Escape" &&
        !$("modal").hidden
    ) {
        showModal(false);
    }
});

// ============================================================
// APPLICATION INITIALIZATION
// ============================================================

paintIcons();

setMode("online");

setReceiveMode("online");

go("overview");

// ============================================================
// NATIVE RUST EVENT LISTENER
// ============================================================

if (nativeBridge) {
    (async () => {
        try {
            await nativeBridge.listen(message => {
                try {
                    if (message.error) {
                        toast(
                            "Could not select dropped files: " +
                            message.error
                        );

                        return;
                    }

                    if (message.selection) {
                        if (
                            !["overview", "send"]
                                .includes(state.page)
                        ) {
                            go("send");
                        }

                        displayNativeSelection(
                            message.selection
                        );

                        toast(
                            "Native dropped file metadata selected."
                        );
                    }

                } catch (error) {
                    toast(
                        "Invalid selection: " +
                        String(error)
                    );
                }
            });

            const info =
                await nativeBridge.appInfo();

            document.querySelector(".demo-label").title =
                info.name +
                " " +
                info.version +
                " · Native discovery available; transfer engine not ready";

            const selection =
                await nativeBridge.getSelection();

            if (selection) {
                displayNativeSelection(selection);
            }

        } catch (error) {
            toast(
                "Native bridge initialization failed: " +
                String(error)
            );
        }

        await loadLocalDevice();

    })();
}