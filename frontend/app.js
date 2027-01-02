"use strict";

const $ = id => document.getElementById(id);

const nativeBridge =
    window.HyperTransferNative.createBridge(window.__TAURI__);

// ============================================================
// APPLICATION STATE
// ============================================================

let selectingNative = false;
let destinationBusy = false;
let interfacesBusy = false;
let scanBusy = false;
let operationBusy = false;
let pollBusy = false;
let pollTimer = null;
let pollGeneration = 0;

const completedJobs = new Set();
const liveLabels = new Map();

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
    receiveMode: "online",
    onlineSpeed: 125,
    offlineSpeed: 1000,
    efficiency: 90,
    page: "overview",

    file: null,
    selected: 0,
    onlinePaired: false,
    confirmedRecipient: null,

    receiveCode: "HT-4821",
    localDevice: null,
    interfaces: [],
    offlinePeers: [],
    destination: null,

    nativeReady: false,
    statusReady: false,
    live: null,
    demo: null,
    activityKind: null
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
        element.disabled = Boolean(disabled);
    }
}

function bind(id, event, handler) {
    $(id)?.addEventListener(event, handler);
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

    settings: '<circle cx="12" cy="12" r="3"/><path d="m10 3-1 3-2 .8-3-.7-2 3 2 2.2v2.4l-2 2.2 2 3 3-.7 2 .8 1 3h4l1-3 2-.8 3 .7 2-3-2-2.2-2-2.4 2-2.2-2-3-3 .7-2-.8-1-3z"/>',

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

    check: '<circle cx="12" cy="12" r="9"/><path d="m8 12 3 3 5-6"/>',

    folder: '<path d="M3 7h7l2 2h9v11H3zM3 7V4h7l2 3"/>'
};

function icon(name) {
    return '<svg viewBox="0 0 24 24" aria-hidden="true">' +
        (glyphs[name] || glyphs.file) +
        "</svg>";
}

function paintIcons(root = document) {
    root.querySelectorAll("i[data-icon]").forEach(element => {
        element.innerHTML = icon(element.dataset.icon);
    });
}

function buttonLabel(id, iconName, text) {
    const button = $(id);

    if (!button) return;

    const element = document.createElement("i");

    element.dataset.icon = iconName;

    button.replaceChildren(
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
    setText("toast", message);

    $("toast").classList.add("visible");

    clearTimeout(toastTimer);

    toastTimer = setTimeout(() => {
        $("toast").classList.remove("visible");
    }, 3500);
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
// FILE SIZE AND TIME UTILITIES
// ============================================================

function humanTime(seconds) {
    if (!Number.isFinite(seconds)) return "—";

    const t = Math.max(0, Math.ceil(seconds));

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
    if (!Number.isFinite(gb)) return "—";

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

function humanBytes(value) {
    try {
        // Preserve exact accounting in Rust and BigInt.
        // Number is used only for approximate display.
        return humanGB(
            Number(BigInt(value)) / 1e9
        );
    } catch {
        return "—";
    }
}

function formatSpeed(value) {
    if (!Number.isFinite(value)) return "—";

    return value.toFixed(2) + " MB/s";
}

function percentage(value) {
    return Math.min(
        100,
        Math.max(0, Number(value) || 0)
    );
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
// TRANSFER LOCKS
// ============================================================

function liveRunning() {
    return state.live?.running === true;
}

function demoRunning() {
    return Boolean(
        state.demo &&
        ["running", "paused"].includes(
            state.demo.status
        )
    );
}

function networkLocked() {
    return (
        operationBusy ||
        liveRunning() ||
        demoRunning()
    );
}

function nativeAvailable() {
    return Boolean(
        nativeBridge &&
        state.nativeReady &&
        state.statusReady
    );
}

// ============================================================
// APPLICATION CONTROL STATE
// ============================================================

function updateControls() {
    const locked = networkLocked();

    const progress = state.live?.progress;

    const receiving =
        progress?.direction === "receive";

    const canCancel =
        liveRunning() &&
        !operationBusy &&
        !progress?.cancelRequested;

    const canStartNative =
        nativeAvailable() &&
        !locked;

    setDisabled("onlineBtn", locked);
    setDisabled("offlineBtn", locked);

    setDisabled(
        "chooseFiles",
        locked || selectingNative
    );

    setDisabled(
        "clearFile",
        locked || selectingNative
    );

    document.querySelectorAll(".chip").forEach(button => {
        button.disabled = locked || selectingNative;
    });

    setDisabled("peerEndpoint", locked);
    setDisabled("peerFingerprint", locked);

    setDisabled(
        "offlinePairBtn",
        !canStartNative ||
        !inputValue("peerEndpoint") ||
        !validFingerprint(inputValue("peerFingerprint"))
    );

    setDisabled(
        "receiveInterface",
        locked || interfacesBusy || !nativeAvailable()
    );

    setDisabled(
        "receiverPeerFingerprint",
        locked || !nativeAvailable()
    );

    setDisabled(
        "pickReceiveDirectory",
        !canStartNative || destinationBusy
    );

    setDisabled(
        "clearReceiveDirectory",
        !canStartNative ||
        destinationBusy ||
        !state.destination
    );

    setDisabled(
        "startReceiver",
        !canStartNative ||
        destinationBusy ||
        interfacesBusy ||
        !state.destination ||
        !inputValue("receiveInterface") ||
        !validFingerprint(
            inputValue("receiverPeerFingerprint")
        )
    );

    setDisabled(
        "cancelReceiver",
        !receiving || !canCancel
    );

    setDisabled(
        "copyEndpoint",
        !receiving ||
        !liveRunning() ||
        !state.live?.listenerEndpoint
    );

    document
        .querySelectorAll(".receive-mode")
        .forEach(button => {
            button.disabled = locked;
        });

    const confirmed = state.confirmedRecipient;

    const matchingRecipient = Boolean(
        confirmed &&
        confirmed.endpoint === inputValue("peerEndpoint") &&
        confirmed.fingerprint ===
            inputValue("peerFingerprint").toLowerCase()
    );

    const offlineCanSend =
        canStartNative &&
        !selectingNative &&
        Boolean(state.file?.native) &&
        !state.file?.sample &&
        matchingRecipient;

    const onlineCanDemo =
        !locked &&
        !selectingNative &&
        Boolean(state.file) &&
        (!nativeBridge || state.statusReady);

    setDisabled(
        "startBtn",
        state.mode === "offline"
            ? !offlineCanSend
            : !onlineCanDemo
    );

    if (state.activityKind === "live") {
        setDisabled("pauseBtn", true);
        setDisabled("cancelBtn", !canCancel);
    }
}

// ============================================================
// LOCAL DEVICE IDENTITY
// ============================================================

async function loadLocalDevice() {
    if (!nativeBridge) {
        setText("localFingerprint", "Desktop app required");
        setText("senderFingerprint", "Desktop app required");
        return;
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

    } catch (error) {
        toast(
            "Device identity unavailable: " +
            String(error)
        );
    }
}

// ============================================================
// LOCAL NETWORK INTERFACES
// ============================================================

async function loadLocalInterfaces() {
    const select = $("receiveInterface");

    if (
        !nativeBridge ||
        !select ||
        interfacesBusy ||
        networkLocked()
    ) {
        return;
    }

    interfacesBusy = true;

    updateControls();

    try {
        const interfaces =
            await nativeBridge.getLocalInterfaces();

        state.interfaces = interfaces;

        const previous = select.value;

        select.replaceChildren();

        const placeholder =
            document.createElement("option");

        placeholder.value = "";

        placeholder.textContent =
            "Select a network interface";

        select.append(placeholder);

        const seen = new Set();

        for (const item of interfaces) {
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

    } catch (error) {
        toast(
            "Network detection failed: " +
            String(error)
        );

    } finally {
        interfacesBusy = false;

        updateControls();
    }
}

// ============================================================
// NATIVE DESTINATION SELECTION
// ============================================================

function renderDestination() {
    setText(
        "receiveDestinationPath",
        state.destination?.displayPath ||
        "No destination folder selected"
    );

    updateControls();
}

async function chooseReceiveDirectory() {
    if (
        !nativeAvailable() ||
        destinationBusy ||
        networkLocked()
    ) {
        return;
    }

    destinationBusy = true;

    updateControls();

    try {
        const destination =
            await nativeBridge.pickReceiveDirectory();

        if (destination) {
            state.destination = destination;

            toast("Receive destination selected.");
        }

    } catch (error) {
        toast(
            "Could not choose destination: " +
            String(error)
        );

    } finally {
        destinationBusy = false;

        renderDestination();
    }
}

async function clearReceiveDirectory() {
    if (
        !nativeAvailable() ||
        destinationBusy ||
        networkLocked()
    ) {
        return;
    }

    destinationBusy = true;

    updateControls();

    try {
        await nativeBridge.clearReceiveDirectory();

        state.destination = null;

    } catch (error) {
        toast(
            "Could not clear destination: " +
            String(error)
        );

    } finally {
        destinationBusy = false;

        renderDestination();
    }
}

// ============================================================
// NEARBY DEVICE DISCOVERY
// ============================================================

async function scanNearbyDevices() {
    if (scanBusy) return;

    if (!nativeBridge) {
        toast("Open the desktop app for real discovery.");
        return;
    }

    scanBusy = true;

    setDisabled("refreshDevices", true);
    setDisabled("discoverAll", true);

    toast("Searching for nearby devices...");

    try {
        const records =
            await nativeBridge.scanNearbyDevices();

        state.offlinePeers = records.map(record => ({
            name: record.displayName,
            type: "HyperTransfer device",
            icon: "laptop",
            mode: "offline",
            meta: "Local network · Unverified",
            endpoints:
                Array.isArray(record.endpoints)
                    ? record.endpoints.filter(
                        value => typeof value === "string"
                    )
                    : []
        }));

        if (state.mode === "offline") {
            state.selected = -1;
            renderPeers();
        }

        renderAllDevices();

        toast(
            state.offlinePeers.length
                ? state.offlinePeers.length +
                  " nearby device(s) discovered."
                : "No receivers found. Try a manual address."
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
// OFFLINE RECIPIENT CONFIRMATION
// ============================================================

function invalidateRecipient() {
    state.confirmedRecipient = null;

    setText(
        "offlinePairBtn",
        "Confirm details"
    );

    setText(
        "offlinePairStatus",
        "Enter and independently verify the receiver's fingerprint."
    );

    updateControls();
}

function confirmRecipient() {
    if (
        !nativeAvailable() ||
        networkLocked() ||
        state.mode !== "offline"
    ) {
        return;
    }

    const endpoint =
        inputValue("peerEndpoint");

    const fingerprint =
        inputValue("peerFingerprint").toLowerCase();

    if (!endpoint) {
        toast("Enter the receiver's IP address and port.");
        return;
    }

    if (!validFingerprint(fingerprint)) {
        toast("Enter a valid 64-character fingerprint.");
        return;
    }

    state.confirmedRecipient = {
        endpoint,
        fingerprint
    };

    setText(
        "offlinePairBtn",
        "Details confirmed"
    );

    setText(
        "offlinePairStatus",
        "Ready to authenticate when the file transfer starts."
    );

    updateControls();
}

// ============================================================
// DEVICE SELECTION
// ============================================================

function selectPeer(peer, index) {
    if (networkLocked()) return;

    state.selected = index;

    if (state.mode === "offline") {
        if ($("peerEndpoint")) {
            $("peerEndpoint").value =
                peer.endpoints[0] || "";
        }

        // Never automatically trust an advertised
        // device fingerprint.
        if ($("peerFingerprint")) {
            $("peerFingerprint").value = "";
        }

        invalidateRecipient();

    } else {
        state.onlinePaired = false;

        setText("pairBtn", "Pair");
    }

    renderPeers();

    updateEstimate();
}

function renderPeers() {
    const list = $("deviceList");

    list.replaceChildren();

    const devices = available();

    if (!devices.length) {
        const message =
            document.createElement("p");

        message.className = "tiny-note";

        message.textContent =
            nativeBridge
                ? "No nearby receivers. Refresh or enter an address manually."
                : "Desktop application required for real discovery.";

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
                <span class="device-meta"></span>
            </div>
            <span class="radio"></span>
        `;

        button.querySelector(".device-name")
            .textContent = peer.name;

        button.querySelector(".device-meta")
            .textContent =
                peer.meta +
                (
                    peer.endpoints?.length
                        ? " · " + peer.endpoints[0]
                        : ""
                );

        button.onclick = () =>
            selectPeer(peer, index);

        list.append(button);
    });

    paintIcons(list);
}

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

// ============================================================
// TRANSFER MODE
// ============================================================

function applySendMode(mode, scan = true) {
    state.mode = mode;

    state.selected =
        mode === "online" ? 0 : -1;

    state.onlinePaired = false;
    state.confirmedRecipient = null;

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
            : "Discover and authenticate a nearby receiver."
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
            : "Encrypted local TCP"
    );

    setText(
        "metricMode",
        mode === "online" ? "Online" : "Offline"
    );

    setText(
        "metricModeSub",
        mode === "online"
            ? "Internet · Online demo"
            : "Local link · No internet required"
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

    setText(
        "offlinePairBtn",
        "Confirm details"
    );

    setText(
        "offlinePairStatus",
        "Enter and verify the receiver's details."
    );

    buttonLabel(
        "startBtn",
        "send",
        mode === "online"
            ? "Start demo transfer"
            : "Start file transfer"
    );

    renderPeers();

    updateEstimate();

    if (mode === "offline" && scan) {
        loadLocalDevice();
        scanNearbyDevices();
    }
}

function setMode(mode) {
    if (!networkLocked()) {
        applySendMode(mode);
    }
}

// ============================================================
// RECEIVE MODE
// ============================================================

function applyReceiveMode(mode) {
    state.receiveMode = mode;

    document
        .querySelectorAll(".receive-mode")
        .forEach(button => {
            const selected =
                button.dataset.receive === mode;

            button.classList.toggle(
                "selected",
                selected
            );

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
}

function setReceiveMode(mode) {
    if (networkLocked()) return;

    applyReceiveMode(mode);

    if (mode === "offline") {
        loadLocalDevice();
        loadLocalInterfaces();
        renderDestination();
    }

    renderReceiver();
    updateControls();
}

// ============================================================
// TRANSFER TIME ESTIMATOR
// ============================================================

function updateEstimate() {
    const bandwidth = speed();
    const effectiveSpeed = effective();

    $("metricBandwidth").innerHTML =
        bandwidth.toLocaleString() +
        " <em>Mbps</em>";

    setText(
        "bandwidthValue",
        bandwidth.toLocaleString()
    );

    setText(
        "effectiveLabel",
        formatSpeed(effectiveSpeed / 8)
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
        const estimate =
            state.file.gb * 8000 / effectiveSpeed;

        setText(
            "estimateTime",
            humanTime(estimate)
        );

        $("estimateTime").className =
            estimate <= 900
                ? "good"
                : "warn";

        setText(
            "estimateNote",
            estimate <= 900
                ? "Within 15-minute target (model)"
                : "Exceeds 15-minute target (model)"
        );
    }

    updateControls();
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

    setHidden("fileRow", false);

    setText("fileName", name);

    setText(
        "fileSize",
        humanGB(gb) +
        (
            sample
                ? " · Sample file"
                : native
                    ? " · Native file selection"
                    : " · Browser metadata"
        )
    );

    $("fileSize").title =
        native
            ? native.totalBytes + " bytes"
            : "";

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

    $("fileInput").value = "";
    $("fileName").title = "";
    $("fileSize").title = "";

    setHidden("fileRow", true);

    document.querySelectorAll(".chip").forEach(chip => {
        chip.classList.remove("selected");
    });

    updateEstimate();
}

function fileList(files) {
    if (!files.length || networkLocked()) return;

    const selected = Array.from(files);

    selectFile(
        selected.length === 1
            ? selected[0].name
            : selected.length + " selected files",

        selected.reduce(
            (sum, file) => sum + file.size,
            0
        ) / 1e9,

        selected.length,
        false
    );

    toast("Browser file metadata selected; native app required for transfer.");
}

// ============================================================
// RUST NATIVE FILE SELECTION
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
    if (networkLocked() || selectingNative) return;

    if (!nativeBridge) {
        $("fileInput").click();
        return;
    }

    selectingNative = true;

    updateControls();

    try {
        const selected =
            await nativeBridge.pick();

        if (selected) {
            displayNativeSelection(selected);

            toast("Native files selected.");
        }

    } catch (error) {
        toast(
            "Could not select files: " +
            String(error)
        );

    } finally {
        selectingNative = false;

        updateControls();
    }
}

async function clearNativeFile() {
    if (networkLocked() || selectingNative) {
        return false;
    }

    selectingNative = true;

    updateControls();

    try {
        if (nativeBridge) {
            await nativeBridge.clear();
        }

        clearFile();

        return true;

    } catch (error) {
        toast(
            "Could not clear files: " +
            String(error)
        );

        return false;

    } finally {
        selectingNative = false;

        updateControls();
    }
}

// ============================================================
// REAL TRANSFER STATUS FORMATTING
// ============================================================

const phaseLabels = {
    waiting: "Waiting for sender",
    connecting: "Connecting",
    authenticating: "Authenticating",
    negotiating: "Negotiating",
    transferring: "Transferring",
    verifying: "Verifying",
    completed: "Completed",
    cancelled: "Cancelled",
    failed: "Failed"
};

function transferPhase(status) {
    if (
        status.running &&
        status.progress?.cancelRequested
    ) {
        return "Cancelling";
    }

    return phaseLabels[
        status.progress?.phase
    ] || "Ready";
}

function targetLabel(progress) {
    if (progress.phase === "completed") {
        return progress.targetMet
            ? "Within target"
            : "Over target";
    }

    if (
        progress.phase === "cancelled" ||
        progress.phase === "failed"
    ) {
        return "Not completed";
    }

    if (progress.targetExceeded) {
        return "Over target";
    }

    if (progress.estimatedWithinTarget === true) {
        return "Within target (est.)";
    }

    if (progress.estimatedWithinTarget === false) {
        return "Over target (est.)";
    }

    return "Estimating";
}

function setTarget(id, progress) {
    const element = $(id);

    if (!element) return;

    element.textContent =
        targetLabel(progress);

    element.className =
        progress.targetExceeded ||
        progress.targetMet === false ||
        progress.estimatedWithinTarget === false
            ? "warn"
            : progress.targetMet === true ||
              progress.estimatedWithinTarget === true
                ? "good"
                : "";
}

function progressName(status) {
    const progress = status.progress;

    return liveLabels.get(status.jobId) ||
        (
            progress.totalFiles
                ? progress.totalFiles + " file(s)"
                : progress.direction === "receive"
                    ? "Incoming transfer"
                    : "Outgoing transfer"
        );
}

// ============================================================
// RENDER ACTUAL TRANSFER PROGRESS
// ============================================================

function renderLiveTransfer() {
    const status = state.live;

    if (!status?.progress) return;

    const progress = status.progress;

    const percent =
        percentage(progress.percentage);

    const direction =
        progress.direction === "receive"
            ? "Receiving"
            : "Sending";

    setHidden("emptyTransfer", true);
    setHidden("transferCard", false);

    setText(
        "activeName",
        progress.currentFile ||
        progressName(status)
    );

    setText(
        "activeMeta",
        direction +
        " · Offline · " +
        (status.peerEndpoint || "Local network")
    );

    setText(
        "transferStatus",
        state.statusReady
            ? transferPhase(status)
            : "Status unavailable"
    );

    $("transferStatus").className =
        "status-tag " +
        (
            ["failed", "cancelled"].includes(
                progress.phase
            )
                ? "cancelled"
                : progress.cancelRequested && status.running
                    ? "paused"
                    : ""
        );

    setText(
        "activeSubtitle",
        progress.error ||
        (
            progress.phase === "completed"
                ? "All required transfer acknowledgements completed."
                : "Authenticated offline file transfer."
        )
    );

    $("progressFill").style.width =
        percent + "%";

    setText(
        "progressText",
        percent.toFixed(1) + "%"
    );

    setText(
        "progressBytes",
        humanBytes(progress.transferredBytes) +
        " of " +
        humanBytes(progress.totalBytes)
    );

    $("progressBytes").title =
        progress.transferredBytes + " / " +
        progress.totalBytes + " bytes";

    setText(
        "elapsedLabel",
        "Elapsed: " +
        humanTime(progress.elapsedSeconds)
    );

    setText(
        "transferSpeed",
        formatSpeed(progress.mbPerSecond)
    );

    setText(
        "eta",
        humanTime(progress.etaSeconds)
    );

    setTarget(
        "deadline",
        progress
    );

    setText(
        "transferHint",
        "Measured payload speed · Pause/resume pending"
    );

    buttonLabel(
        "pauseBtn",
        "pause",
        "Pause"
    );

    if ($("pauseBtn")) {
        $("pauseBtn").title =
            "Pause and resume will be implemented in Module 06.";
    }

    setDisabled("pauseBtn", true);

    setDisabled(
        "cancelBtn",
        !status.running ||
        operationBusy ||
        progress.cancelRequested
    );
}

// ============================================================
// RENDER RECEIVER PROGRESS
// ============================================================

function renderReceiver() {
    const status = state.live;

    const progress = status?.progress;

    const receiving =
        progress?.direction === "receive";

    setText(
        "receiverEndpoint",
        receiving && status.running
            ? status.listenerEndpoint || "—"
            : "—"
    );

    let message = "Receiver is idle.";

    if (!nativeBridge) {
        message =
            "Open the desktop app to receive actual files.";

    } else if (receiving) {
        if (progress.phase === "waiting" && status.running) {
            message = status.advertising
                ? "Waiting for the approved sender."
                : "Receiver listening. Share your address manually.";

        } else if (progress.phase === "completed") {
            message =
                "Files received and verified successfully.";

        } else {
            message =
                progress.error ||
                transferPhase(status);
        }

        if (status.warning) {
            message += " " + status.warning;
        }

        if (progress.cancelRequested && status.running) {
            message = "Cancellation requested. Waiting for cleanup.";
        }
    }

    if (!state.statusReady && nativeBridge) {
        message += " Live status is temporarily unavailable.";
    }

    setText(
        "receiverStatus",
        message
    );

    setHidden(
        "receiveLiveProgress",
        !receiving
    );

    if (receiving) {
        const percent =
            percentage(progress.percentage);

        setText(
            "receiveProgressName",
            progress.currentFile ||
            progressName(status)
        );

        setText(
            "receiveProgressText",
            percent.toFixed(1) + "%"
        );

        if ($("receiveProgressFill")) {
            $("receiveProgressFill").style.width =
                percent + "%";
        }

        setText(
            "receiveProgressBytes",
            humanBytes(progress.transferredBytes) +
            " of " +
            humanBytes(progress.totalBytes)
        );

        setText(
            "receiveProgressSpeed",
            formatSpeed(progress.mbPerSecond)
        );

        setText(
            "receiveProgressEta",
            humanTime(progress.etaSeconds)
        );

        setText(
            "receiveProgressElapsed",
            humanTime(progress.elapsedSeconds)
        );

        setTarget(
            "receiveProgressTarget",
            progress
        );
    }

    updateControls();
}

// ============================================================
// PROCESS ACTUAL BACKEND STATUS
// ============================================================

function applyLiveStatus(status, label = null) {
    if (
        !status ||
        typeof status.running !== "boolean"
    ) {
        throw new Error("Invalid native transfer status");
    }

    const previousId =
        state.live?.jobId;

    const newJob = Boolean(
        status.jobId &&
        status.jobId !== previousId
    );

    if (status.jobId && label) {
        liveLabels.set(
            status.jobId,
            label
        );
    }

    state.live = status;
    state.statusReady = true;

    const progress = status.progress;

    if (progress) {
        if (newJob || status.running) {
            state.activityKind = "live";
        }

        if (newJob && status.running) {
            if (progress.direction === "receive") {
                applyReceiveMode("offline");

            } else if (state.mode !== "offline") {
                applySendMode("offline", false);
            }
        }

        // Record completed jobs once per application session.
        if (
            status.jobId &&
            !status.running &&
            ["completed", "failed", "cancelled"]
                .includes(progress.phase) &&
            !completedJobs.has(status.jobId)
        ) {
            completedJobs.add(status.jobId);

            if (progress.phase === "completed") {
                history.unshift({
                    name: progressName(status),

                    recipient:
                        status.peerEndpoint ||
                        "Local network",

                    mode:
                        progress.direction === "receive"
                            ? "Offline received"
                            : "Offline sent",

                    size:
                        humanBytes(progress.totalBytes),

                    status: "Verified"
                });

                toast("File transfer completed and verified.");

            } else if (progress.phase === "cancelled") {
                toast("Transfer cancelled.");

            } else {
                toast(
                    progress.error ||
                    "Transfer failed."
                );
            }

            renderHistory();
        }
    }

    renderActivity();
    renderReceiver();
    updateControls();
}

// ============================================================
// POLL REAL TRANSFER PROGRESS
// ============================================================

function schedulePoll(delay = null) {
    if (!nativeBridge) return;

    clearTimeout(pollTimer);

    const interval =
        delay ??
        (liveRunning() ? 250 : 1000);

    pollTimer = setTimeout(
        pollTransferStatus,
        interval
    );
}

async function pollTransferStatus() {
    if (!nativeBridge) return;

    if (pollBusy || operationBusy) {
        schedulePoll(250);
        return;
    }

    pollBusy = true;

    const generation =
        pollGeneration;

    try {
        const status =
            await nativeBridge.getTransferStatus();

        // Ignore results from polling requests that began
        // before a newer start or cancellation operation.
        if (
            generation === pollGeneration &&
            !operationBusy
        ) {
            applyLiveStatus(status);
        }

    } catch (error) {
        if (generation === pollGeneration) {
            const previouslyReady =
                state.statusReady;

            state.statusReady = false;

            if (previouslyReady) {
                toast(
                    "Transfer status temporarily unavailable."
                );
            }

            renderActivity();
            renderReceiver();
        }

    } finally {
        pollBusy = false;

        schedulePoll();
    }
}

// ============================================================
// START BACKGROUND NATIVE OPERATION
// ============================================================

async function startNativeOperation(
    action,
    label = null
) {
    if (
        !nativeAvailable() ||
        networkLocked()
    ) {
        toast("Another operation is active or the native engine is unavailable.");
        return;
    }

    operationBusy = true;

    pollGeneration += 1;

    updateControls();

    try {
        const status = await action();

        applyLiveStatus(
            status,
            label
        );

    } catch (error) {
        state.statusReady = false;

        toast(
            "Could not start transfer: " +
            String(error)
        );

    } finally {
        operationBusy = false;

        updateControls();

        schedulePoll(0);
    }
}

// ============================================================
// START REAL FILE SENDER
// ============================================================

async function startFileSender() {
    if (
        !nativeAvailable() ||
        networkLocked()
    ) {
        return;
    }

    if (
        selectingNative ||
        !state.file?.native ||
        state.file?.sample
    ) {
        toast("Select an actual file using the native picker.");
        return;
    }

    const recipient =
        state.confirmedRecipient;

    if (
        !recipient ||
        recipient.endpoint !==
            inputValue("peerEndpoint") ||
        recipient.fingerprint !==
            inputValue("peerFingerprint").toLowerCase()
    ) {
        toast("Confirm the receiver's address and fingerprint.");
        return;
    }

    const label = state.file.name;

    setText(
        "offlinePairStatus",
        "The transfer engine will authenticate the receiver."
    );

    await startNativeOperation(
        () => nativeBridge.startFileSender(
            recipient.endpoint,
            recipient.fingerprint
        ),

        label
    );
}

// ============================================================
// START REAL FILE RECEIVER
// ============================================================

async function startFileReceiver() {
    if (
        !nativeAvailable() ||
        networkLocked() ||
        destinationBusy ||
        interfacesBusy
    ) {
        return;
    }

    if (!state.destination) {
        toast("Choose a destination folder first.");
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
        toast("Enter the sender's verified fingerprint.");
        return;
    }

    setText(
        "receiverStatus",
        "Starting secure file receiver..."
    );

    await startNativeOperation(
        () => nativeBridge.startFileReceiver(
            bindAddress,
            fingerprint
        )
    );
}

// ============================================================
// CANCEL ACTUAL TRANSFER
// ============================================================

async function cancelLiveTransfer() {
    const status = state.live;

    if (
        !nativeBridge ||
        operationBusy ||
        !status?.running ||
        !status.jobId ||
        status.progress?.cancelRequested
    ) {
        return;
    }

    operationBusy = true;

    pollGeneration += 1;

    updateControls();

    try {
        const result =
            await nativeBridge.cancelTransfer(
                status.jobId
            );

        applyLiveStatus(result);

        toast("Cancellation requested.");

    } catch (error) {
        toast(
            "Could not cancel transfer: " +
            String(error)
        );

    } finally {
        operationBusy = false;

        updateControls();

        schedulePoll(0);
    }
}

// ============================================================
// ONLINE DEMO PROGRESS
// ============================================================

function renderDemoTransfer() {
    const transfer = state.demo;

    if (!transfer) return;

    setHidden("emptyTransfer", true);
    setHidden("transferCard", false);

    setText(
        "activeName",
        transfer.name
    );

    setText(
        "activeMeta",
        humanGB(transfer.gb) +
        " · " +
        transfer.recipient +
        " · Online demo"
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
        "Online simulation — no real file bytes transferred."
    );

    $("progressFill").style.width =
        transfer.progress * 100 + "%";

    setText(
        "progressText",
        Math.round(
            transfer.progress * 100
        ) + "%"
    );

    setText(
        "progressBytes",
        humanGB(
            transfer.gb * transfer.progress
        ) +
        " of " +
        humanGB(transfer.gb) +
        " simulated"
    );

    setText(
        "elapsedLabel",
        "Model elapsed: " +
        humanTime(
            transfer.estimate *
            transfer.progress
        )
    );

    setText(
        "transferSpeed",
        formatSpeed(transfer.eff / 8)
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
            ? "Within target (model)"
            : "Over target (model)"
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

    if ($("pauseBtn")) {
        $("pauseBtn").title = "Demo control";
    }

    setText(
        "transferHint",
        "Accelerated demonstration only"
    );

    const active =
        ["running", "paused"].includes(
            transfer.status
        );

    setDisabled("pauseBtn", !active);
    setDisabled("cancelBtn", !active);
}

// ============================================================
// SHARED ACTIVE TRANSFER PANEL
// ============================================================

function renderActivity() {
    if (
        state.activityKind === "live" &&
        state.live?.progress
    ) {
        renderLiveTransfer();

    } else if (
        state.activityKind === "demo" &&
        state.demo
    ) {
        renderDemoTransfer();

    } else {
        setHidden("emptyTransfer", false);
        setHidden("transferCard", true);

        setText("transferStatus", "Ready");
    }

    updateControls();
}

// ============================================================
// START ONLINE DEMONSTRATION
// ============================================================

function startDemoTransfer() {
    if (
        networkLocked() ||
        !state.file ||
        (nativeBridge && !state.statusReady)
    ) {
        return;
    }

    if (!state.onlinePaired) {
        toast("Pair the online demo receiver first.");

        $("pairCode").focus();

        return;
    }

    const recipient =
        available()[state.selected];

    if (!recipient) {
        toast("Select a recipient.");
        return;
    }

    state.demo = {
        ...state.file,

        recipient: recipient.name,

        eff: effective(),

        estimate:
            state.file.gb * 8000 /
            effective(),

        progress: 0,

        status: "running",

        last: performance.now()
    };

    state.activityKind = "demo";

    renderActivity();

    toast("Online demonstration started.");

    $("activityArea").scrollIntoView({
        behavior: "smooth",
        block: "nearest"
    });
}

// ============================================================
// ONLINE DEMONSTRATION TIMER
// ============================================================

setInterval(() => {
    const transfer = state.demo;

    if (
        !transfer ||
        transfer.status !== "running"
    ) {
        return;
    }

    const now = performance.now();

    const elapsed =
        now - transfer.last;

    transfer.last = now;

    transfer.progress = Math.min(
        1,
        transfer.progress +
        elapsed / 17000
    );

    if (transfer.progress >= 1) {
        transfer.status = "complete";

        history.unshift({
            name: transfer.name,

            recipient: transfer.recipient,

            mode: "Online demo",

            size: humanGB(transfer.gb),

            status: "Demo complete"
        });

        renderHistory();

        toast(
            "Demo complete. No actual online transfer occurred."
        );
    }

    if (state.activityKind === "demo") {
        renderActivity();
    }

}, 120);

// ============================================================
// TRANSFER HISTORY
// ============================================================

function renderHistory() {
    const tbody = $("historyRows");

    tbody.replaceChildren();

    history
        .slice(
            0,
            state.page === "history" ? 100 : 4
        )
        .forEach(record => {
            const row =
                document.createElement("tr");

            const cells = [
                record.name,
                record.recipient,
                record.mode,
                record.size,
                record.status
            ];

            cells.forEach((value, index) => {
                const td =
                    document.createElement("td");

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
        "Choose where to save incoming files."
    ],

    devices: [
        "Devices",
        "Devices",
        "Discover nearby HyperTransfer devices."
    ],

    history: [
        "Transfer history",
        "Transfer history",
        "Review verified offline transfers and demo activity."
    ],

    settings: [
        "Settings",
        "Settings",
        "Customize the connection performance model."
    ]
};

function go(page) {
    if (!pages[page]) return;

    state.page = page;

    const [crumb, title, description] =
        pages[page];

    setText("crumb", crumb);

    document
        .querySelector("#heading h1")
        .innerHTML =
            title +
            '<span class="heading-period">.</span>';

    document
        .querySelector("#heading p")
        .textContent = description;

    setHidden("receiveShortcut", page !== "overview");

    document.querySelectorAll(".nav").forEach(button => {
        const active =
            button.dataset.page === page;

        button.classList.toggle(
            "active",
            active
        );

        if (active) {
            button.setAttribute(
                "aria-current",
                "page"
            );

        } else {
            button.removeAttribute(
                "aria-current"
            );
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

    if (page === "devices") {
        renderAllDevices();
    }

    if (page === "receive") {
        renderDestination();
        renderReceiver();

        if (
            state.receiveMode === "offline" &&
            !networkLocked()
        ) {
            loadLocalDevice();
            loadLocalInterfaces();
        }
    }

    renderHistory();

    window.scrollTo({
        top: 0,
        behavior: "smooth"
    });
}

// ============================================================
// FILE SELECTION EVENTS
// ============================================================

$("chooseFiles").onclick = event => {
    event.stopPropagation();

    chooseLocalFiles();
};

$("dropzone").onclick = event => {
    if (
        event.target !== $("fileInput") &&
        !networkLocked()
    ) {
        chooseLocalFiles();
    }
};

$("dropzone").onkeydown = event => {
    if (
        event.target === $("dropzone") &&
        (event.key === "Enter" ||
         event.key === " ")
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

    if (!networkLocked()) {
        $("dropzone").classList.add(
            "drag-over"
        );
    }
};

$("dropzone").ondragleave = () => {
    $("dropzone").classList.remove(
        "drag-over"
    );
};

$("dropzone").ondrop = event => {
    event.preventDefault();

    $("dropzone").classList.remove(
        "drag-over"
    );

    if (
        !nativeBridge &&
        !networkLocked()
    ) {
        fileList(event.dataTransfer.files);
    }
};

document.querySelectorAll(".chip").forEach(button => {
    button.onclick = async () => {
        if (networkLocked()) return;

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

$("clearFile").onclick =
    () => clearNativeFile();

// ============================================================
// MODE AND BANDWIDTH EVENTS
// ============================================================

$("onlineBtn").onclick =
    () => setMode("online");

$("offlineBtn").onclick =
    () => setMode("offline");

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
// ONLINE DEMO PAIRING EVENTS
// ============================================================

$("pairBtn").onclick = () => {
    if (networkLocked()) return;

    if (
        inputValue("pairCode").toUpperCase() ===
        state.receiveCode
    ) {
        state.onlinePaired = true;

        setText("pairBtn", "Paired");

        toast("Demo pairing successful.");

    } else {
        toast(
            "Enter the demo receiver code: " +
            state.receiveCode
        );
    }
};

$("pairCode").oninput = () => {
    state.onlinePaired = false;

    setText("pairBtn", "Pair");
};

// ============================================================
// DISCOVERY EVENTS
// ============================================================

$("refreshDevices").onclick = () => {
    if (state.mode === "offline") {
        scanNearbyDevices();

    } else {
        renderPeers();

        toast("Demo peer list refreshed.");
    }
};

$("discoverAll").onclick =
    () => scanNearbyDevices();

// ============================================================
// OFFLINE TRANSFER EVENTS
// ============================================================

bind(
    "offlinePairBtn",
    "click",
    confirmRecipient
);

bind("peerEndpoint", "input", () => {
    state.selected = -1;

    invalidateRecipient();

    renderPeers();
});

bind(
    "peerFingerprint",
    "input",
    invalidateRecipient
);

bind(
    "pickReceiveDirectory",
    "click",
    chooseReceiveDirectory
);

bind(
    "clearReceiveDirectory",
    "click",
    clearReceiveDirectory
);

bind(
    "startReceiver",
    "click",
    startFileReceiver
);

bind(
    "cancelReceiver",
    "click",
    cancelLiveTransfer
);

bind(
    "receiveInterface",
    "change",
    updateControls
);

bind(
    "receiverPeerFingerprint",
    "input",
    updateControls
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
    if (
        state.live?.running &&
        state.live?.progress?.direction === "receive"
    ) {
        copyText(
            state.live.listenerEndpoint,
            "Receiver address"
        );
    }
});

// ============================================================
// START TRANSFER BUTTON
// ============================================================

$("startBtn").onclick = () => {
    if (state.mode === "offline") {
        startFileSender();

    } else {
        startDemoTransfer();
    }
};

// ============================================================
// PAUSE AND RESUME
// ============================================================

$("pauseBtn").onclick = () => {
    if (state.activityKind !== "demo") {
        return;
    }

    const transfer = state.demo;

    if (!transfer) return;

    if (transfer.status === "running") {
        transfer.status = "paused";

    } else if (transfer.status === "paused") {
        transfer.status = "running";

        transfer.last = performance.now();
    }

    renderActivity();
};

// ============================================================
// CANCEL TRANSFER BUTTON
// ============================================================

$("cancelBtn").onclick = () => {
    if (state.activityKind === "live") {
        cancelLiveTransfer();

    } else if (state.demo) {
        state.demo.status = "cancelled";

        renderActivity();

        toast("Demo transfer cancelled.");
    }
};

// ============================================================
// NAVIGATION EVENTS
// ============================================================

document.querySelectorAll(".nav").forEach(button => {
    button.onclick =
        () => go(button.dataset.page);
});

$("receiveShortcut").onclick =
    () => go("receive");

$("viewHistory").onclick =
    () => go("history");

document
    .querySelectorAll(".receive-mode")
    .forEach(button => {
        button.onclick = () =>
            setReceiveMode(
                button.dataset.receive
            );
    });

// ============================================================
// ONLINE DEMO RECEIVER CODE
// ============================================================

$("newCode").onclick = () => {
    if (networkLocked()) return;

    state.receiveCode =
        "HT-" +
        Math.floor(
            1000 + Math.random() * 9000
        );

    setText(
        "receiveCode",
        state.receiveCode
    );

    $("pairCode").value =
        state.receiveCode;

    state.onlinePaired = false;

    setText("pairBtn", "Pair");

    const note =
        $("onlineRecipients")
            .querySelector(".tiny-note");

    if (note) {
        note.textContent =
            "Demo code: " +
            state.receiveCode;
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
    setHidden("modal", !visible);

    if (visible) {
        $("closeModal").focus();

    } else {
        $("help").focus();
    }
}

$("help").onclick =
    () => showModal(true);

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

applySendMode("online", false);

applyReceiveMode("online");

renderDestination();

renderActivity();

go("overview");

// ============================================================
// INITIALIZE NATIVE BACKEND
// ============================================================

async function initializeNative() {
    if (!nativeBridge) return;

    try {
        const info =
            await nativeBridge.appInfo();

        state.nativeReady =
            info.offlineTransferEngineReady === true;

        document.querySelector(".demo-label").title =
            info.name +
            " " +
            info.version +
            (
                state.nativeReady
                    ? " · Offline transfer engine available"
                    : " · Transfer engine unavailable"
            );

    } catch (error) {
        toast(
            "Native engine initialization failed: " +
            String(error)
        );
    }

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
                    // A running transfer owns an independent
                    // snapshot of the original file selection.
                    displayNativeSelection(
                        message.selection
                    );

                    if (
                        !networkLocked() &&
                        !["overview", "send"].includes(
                            state.page
                        )
                    ) {
                        go("send");
                    }

                    toast("Native file selection updated.");
                }

            } catch (error) {
                toast(
                    "Invalid file selection: " +
                    String(error)
                );
            }
        });

        const selection =
            await nativeBridge.getSelection();

        if (selection) {
            displayNativeSelection(selection);
        }

    } catch (error) {
        toast(
            "Native file integration failed: " +
            String(error)
        );
    }

    try {
        state.destination =
            await nativeBridge.getReceiveDirectory();

    } catch (error) {
        toast(
            "Destination information unavailable."
        );
    }

    renderDestination();

    await loadLocalDevice();

    // Begin continuous background progress monitoring.
    schedulePoll(0);

    updateControls();
}

initializeNative();