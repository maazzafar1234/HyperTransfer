"use strict";

const $ = id => document.getElementById(id);

const nativeBridge =
    window.HyperTransferNative.createBridge(window.__TAURI__);

let selectingNative = false;

// ==========================================
// ICONS
// ==========================================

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
    return '<svg viewBox="0 0 24 24" aria-hidden="true">' +
        (glyphs[name] || glyphs.file) +
        '</svg>';
}

function paintIcons(root = document) {
    root.querySelectorAll("i[data-icon]").forEach(element => {
        element.innerHTML = icon(element.dataset.icon);
    });
}

paintIcons();

// ==========================================
// DEMO DEVICES
// ==========================================

const peers = [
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
    },
    {
        name: "Studio MacBook",
        type: "macOS",
        icon: "laptop",
        mode: "offline",
        meta: "Local Wi-Fi · Demo"
    },
    {
        name: "Pixel 8",
        type: "Android",
        icon: "phone",
        mode: "offline",
        meta: "Wi-Fi Direct · Demo"
    },
    {
        name: "Workstation",
        type: "Windows",
        icon: "laptop",
        mode: "offline",
        meta: "Ethernet · Demo"
    }
];

// ==========================================
// APPLICATION STATE
// ==========================================

let state = {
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
    receiveCode: "HT-4821"
};

let history = [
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

// ==========================================
// NOTIFICATIONS
// ==========================================

let toastTimer = null;

function toast(message) {
    $("toast").textContent = message;
    $("toast").classList.add("visible");

    clearTimeout(toastTimer);

    toastTimer = setTimeout(() => {
        $("toast").classList.remove("visible");
    }, 3200);
}

// ==========================================
// FILE SIZE AND TIME UTILITIES
// ==========================================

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
    peers.filter(peer => peer.mode === state.mode);

// ==========================================
// DEVICE SELECTION
// ==========================================

function renderPeers() {
    const list = $("deviceList");

    list.replaceChildren();

    available().forEach((peer, index) => {
        const button = document.createElement("button");

        button.className =
            "device-choice" +
            (state.selected === index ? " selected" : "");

        button.setAttribute(
            "aria-pressed",
            state.selected === index
        );

        button.innerHTML = `
            <div class="device-icon">
                <i data-icon="${peer.icon}"></i>
            </div>
            <div class="device-info">
                <span class="device-name"></span>
                <span class="device-meta">
                    <span class="status-dot"></span>
                    ${peer.meta}
                </span>
            </div>
            <span class="radio"></span>
        `;

        button.querySelector(".device-name").textContent =
            peer.name;

        button.onclick = () => {
            state.selected = index;

            renderPeers();
            updateEstimate();
        };

        list.append(button);
    });

    paintIcons(list);
}

// ==========================================
// ONLINE AND OFFLINE MODES
// ==========================================

function setMode(mode) {
    state.mode = mode;
    state.selected = 0;
    state.paired = false;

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
        mode === "online"
    );

    $("offlineBtn").setAttribute(
        "aria-pressed",
        mode === "offline"
    );

    $("onlineRecipients").hidden = mode !== "online";

    $("recipientSub").textContent =
        mode === "online"
            ? "Connect to a remote device."
            : "Choose a nearby device without internet.";

    $("devicesTitle").textContent =
        mode === "online"
            ? "Available peers"
            : "Nearby devices";

    $("transportLabel").textContent =
        mode === "online"
            ? "Direct peer-to-peer"
            : "Local network";

    $("metricMode").textContent =
        mode === "online"
            ? "Online"
            : "Offline";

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

    $("bandwidthMin").textContent = "100 Mbps";

    $("bandwidthMax").textContent =
        mode === "online"
            ? "150 Mbps"
            : "10,000 Mbps";

    $("bandwidthRangeText").textContent =
        mode === "online"
            ? "100–150 Mbps"
            : "100–10,000 Mbps";

    $("pairBtn").textContent = "Pair";

    renderPeers();
    updateEstimate();
}

// ==========================================
// TRANSFER TIME ESTIMATION
// ==========================================

function updateEstimate() {
    const bandwidth = speed();
    const effectiveSpeed = effective();

    $("metricBandwidth").innerHTML =
        bandwidth.toLocaleString() + " <em>Mbps</em>";

    $("bandwidthValue").textContent =
        bandwidth.toLocaleString();

    $("effectiveLabel").textContent =
        (effectiveSpeed / 8).toFixed(2) + " MB/s";

    $("capacityNote").textContent =
        "At " + state.efficiency +
        "% efficiency, up to " +
        humanGB(effectiveSpeed * 900 / 8000) +
        " in 15 minutes.";

    $("efficiencyValue").textContent =
        state.efficiency + "%";

    if (!state.file) {
        $("estimateTime").textContent = "Select a file";
        $("estimateTime").className = "";

        $("estimateNote").textContent =
            "Based on assumed effective speed";
    } else {
        const estimatedSeconds =
            state.file.gb * 8000 / effectiveSpeed;

        $("estimateTime").textContent =
            humanTime(estimatedSeconds);

        $("estimateTime").className =
            estimatedSeconds <= 900
                ? "good"
                : "warn";

        $("estimateNote").textContent =
            estimatedSeconds <= 900
                ? "Within 15-minute target (model)"
                : "Exceeds 15-minute target (model)";
    }

    $("startBtn").disabled =
        !state.file ||
        !!(
            state.transfer &&
            ["running", "paused"].includes(
                state.transfer.status
            )
        );
}

// ==========================================
// FILE SELECTION
// ==========================================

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
    $("fileName").textContent = name;

    $("fileSize").textContent =
        humanGB(gb) +
        (
            sample
                ? " · Sample file"
                : native
                    ? " · Native file metadata"
                    : " · Local metadata only"
        );

    $("fileSize").title =
        native
            ? native.totalBytes + " bytes"
            : "";

    $("fileName").title =
        native
            ? native.files.map(f => f.displayPath).join("\n")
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

    toast("File metadata selected locally; no bytes uploaded.");
}

// ==========================================
// RUST NATIVE FILE BRIDGE
// ==========================================

function displayNativeSelection(selection) {
    const summary =
        window.HyperTransferNative.summarizeSelection(
            selection
        );

    selectFile(
        summary.name,
        summary.gb,
        summary.count,
        false,
        summary
    );
}

async function chooseLocalFiles() {
    // Browser preview fallback
    if (!nativeBridge) {
        $("fileInput").click();
        return;
    }

    if (selectingNative) return;

    selectingNative = true;
    $("chooseFiles").disabled = true;

    try {
        const result = await nativeBridge.pick();

        if (result) {
            displayNativeSelection(result);

            toast(
                "Native file metadata selected. " +
                "No bytes transmitted."
            );
        }
    } catch (error) {
        toast("Could not select files: " + String(error));
    } finally {
        selectingNative = false;
        $("chooseFiles").disabled = false;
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

// ==========================================
// FILE SELECTION EVENTS
// ==========================================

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

// ==========================================
// BANDWIDTH AND MODE EVENTS
// ==========================================

$("onlineBtn").onclick = () => setMode("online");

$("offlineBtn").onclick = () => setMode("offline");

$("bandwidthSlider").oninput = event => {
    if (state.mode === "online") {
        state.onlineSpeed = Number(event.target.value);
    } else {
        state.offlineSpeed = Number(event.target.value);
    }

    updateEstimate();
};

$("efficiency").oninput = event => {
    state.efficiency = Number(event.target.value);

    updateEstimate();
};

// ==========================================
// DEVICE PAIRING DEMO
// ==========================================

$("pairBtn").onclick = () => {
    if (
        $("pairCode").value.trim().toUpperCase() ===
        state.receiveCode
    ) {
        state.paired = true;

        $("pairBtn").textContent = "Paired";

        toast("Demo pairing successful.");
    } else {
        toast(
            "Enter the demo receiver code: " +
            state.receiveCode
        );
    }
};

$("pairCode").oninput = () => {
    state.paired = false;

    $("pairBtn").textContent = "Pair";
};

$("refreshDevices").onclick = () => {
    renderPeers();

    toast("Demo peer list refreshed.");
};

// ==========================================
// TRANSFER PROGRESS DISPLAY
// ==========================================

function renderTransfer() {
    const transfer = state.transfer;

    if (!transfer) return;

    $("emptyTransfer").hidden = true;
    $("transferCard").hidden = false;

    $("activeName").textContent = transfer.name;

    $("activeMeta").textContent =
        humanGB(transfer.gb) +
        " · " + transfer.recipient +
        " · " + transfer.mode;

    $("transferStatus").textContent = {
        running: "Transferring",
        paused: "Paused",
        complete: "Demo complete",
        cancelled: "Cancelled"
    }[transfer.status];

    $("transferStatus").className =
        "status-tag " +
        (
            transfer.status === "paused"
                ? "paused"
                : transfer.status === "cancelled"
                    ? "cancelled"
                    : ""
        );

    $("activeSubtitle").textContent =
        transfer.status === "complete"
            ? "Simulated transfer completed."
            : "End-to-end transfer simulation.";

    $("progressFill").style.width =
        transfer.progress * 100 + "%";

    $("progressText").textContent =
        Math.round(transfer.progress * 100) + "%";

    $("progressBytes").textContent =
        humanGB(transfer.gb * transfer.progress) +
        " of " +
        humanGB(transfer.gb) +
        " simulated";

    $("elapsedLabel").textContent =
        "Model elapsed: " +
        humanTime(transfer.estimate * transfer.progress);

    $("transferSpeed").textContent =
        (transfer.eff / 8).toFixed(2) + " MB/s";

    $("eta").textContent =
        transfer.status === "cancelled"
            ? "—"
            : humanTime(
                transfer.estimate *
                (1 - transfer.progress)
            );

    $("deadline").textContent =
        transfer.estimate <= 900
            ? "Within target"
            : "Over target";

    $("deadline").className =
        transfer.estimate <= 900
            ? "good"
            : "warn";

    $("pauseBtn").innerHTML =
        '<i data-icon="' +
        (
            transfer.status === "paused"
                ? "play"
                : "pause"
        ) +
        '"></i> ' +
        (
            transfer.status === "paused"
                ? "Resume"
                : "Pause"
        );

    paintIcons($("pauseBtn"));

    $("pauseBtn").disabled =
        !["running", "paused"].includes(transfer.status);

    $("cancelBtn").disabled =
        !["running", "paused"].includes(transfer.status);

    updateEstimate();
}

// ==========================================
// START TRANSFER SIMULATION
// ==========================================

$("startBtn").onclick = () => {
    if (!state.file) return;

    if (state.mode === "online" && !state.paired) {
        toast(
            "Pair the online receiver first " +
            "using its demo code."
        );

        $("pairCode").focus();

        return;
    }

    const file = state.file;

    state.transfer = {
        ...file,
        recipient: available()[state.selected].name,
        mode: state.mode === "online" ? "Online" : "Offline",
        eff: effective(),
        estimate: file.gb * 8000 / effective(),
        progress: 0,
        status: "running",
        last: performance.now()
    };

    renderTransfer();

    toast("Demo transfer started. No real data transmitted.");

    $("activityArea").scrollIntoView({
        behavior: "smooth",
        block: "nearest"
    });
};

// ==========================================
// PAUSE, RESUME AND CANCEL
// ==========================================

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
    if (state.transfer) {
        state.transfer.status = "cancelled";

        renderTransfer();

        toast("Demo transfer cancelled.");
    }
};

// ==========================================
// SIMULATED PROGRESS TIMER
// ==========================================

setInterval(() => {
    const transfer = state.transfer;

    if (!transfer || transfer.status !== "running") {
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
            "Simulation complete. " +
            "No actual transfer occurred."
        );
    }

    renderTransfer();
}, 120);

// ==========================================
// TRANSFER HISTORY
// ==========================================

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
                    const span = document.createElement("span");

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

// ==========================================
// ALL DEVICES PAGE
// ==========================================

function renderAllDevices() {
    const container = $("allDevices");

    container.replaceChildren();

    peers.forEach(peer => {
        const element = document.createElement("div");

        element.className = "device-choice";

        element.innerHTML = `
            <div class="device-icon">
                <i data-icon="${peer.icon}"></i>
            </div>
            <div class="device-info">
                <span class="device-name"></span>
                <span class="device-meta"></span>
            </div>
            <span class="status-tag">Demo</span>
        `;

        element.querySelector(".device-name").textContent =
            peer.name;

        element.querySelector(".device-meta").textContent =
            peer.type + " · " + peer.mode;

        container.append(element);
    });

    paintIcons(container);
}

// ==========================================
// APPLICATION NAVIGATION
// ==========================================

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
        "Share a pairing code with the sender."
    ],
    devices: [
        "Devices",
        "Devices",
        "Explore the simulated local and remote devices."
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
    state.page = page;

    const [crumb, title, description] = pages[page];

    $("crumb").textContent = crumb;

    document.querySelector("#heading h1").innerHTML =
        title + '<span class="heading-period">.</span>';

    document.querySelector("#heading p").textContent =
        description;

    $("receiveShortcut").hidden = page !== "overview";

    document.querySelectorAll(".nav").forEach(button => {
        button.classList.toggle(
            "active",
            button.dataset.page === page
        );

        if (button.dataset.page === page) {
            button.setAttribute("aria-current", "page");
        } else {
            button.removeAttribute("aria-current");
        }
    });

    $("overviewArea").hidden =
        page !== "overview";

    $("sendArea").hidden =
        !["overview", "send"].includes(page);

    $("activityArea").hidden =
        !["overview", "send"].includes(page);

    $("historyArea").hidden =
        !["overview", "history"].includes(page);

    $("receiveArea").hidden =
        page !== "receive";

    $("devicesArea").hidden =
        page !== "devices";

    $("settingsArea").hidden =
        page !== "settings";

    $("viewHistory").hidden =
        page === "history";

    renderHistory();

    if (page === "devices") {
        renderAllDevices();
    }

    window.scrollTo({
        top: 0,
        behavior: "smooth"
    });
}

document.querySelectorAll(".nav").forEach(button => {
    button.onclick = () => go(button.dataset.page);
});

$("receiveShortcut").onclick = () => go("receive");

$("viewHistory").onclick = () => go("history");

$("discoverAll").onclick = () => {
    renderAllDevices();

    toast("Sample device list refreshed.");
};

// ==========================================
// RECEIVE FILES DEMO
// ==========================================

document.querySelectorAll(".receive-mode").forEach(button => {
    button.onclick = () => {
        state.receiveMode = button.dataset.receive;

        document.querySelectorAll(".receive-mode").forEach(item => {
            item.classList.toggle("selected", item === button);
        });

        toast(
            "Demo receiver set to " +
            state.receiveMode +
            " mode."
        );
    };
});

$("newCode").onclick = () => {
    state.receiveCode =
        "HT-" + Math.floor(1000 + Math.random() * 9000);

    $("receiveCode").textContent = state.receiveCode;
    $("pairCode").value = state.receiveCode;

    state.paired = false;

    $("pairBtn").textContent = "Pair";

    document.querySelector(".tiny-note").textContent =
        "Demo code: " + state.receiveCode;

    toast("New demo code created.");
};

$("copyCode").onclick = async () => {
    try {
        await navigator.clipboard.writeText(
            state.receiveCode
        );

        toast("Demo code copied.");
    } catch {
        toast("Pairing code: " + state.receiveCode);
    }
};

// ==========================================
// HELP MODAL
// ==========================================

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

// ==========================================
// APPLICATION INITIALIZATION
// ==========================================

setMode("online");

go("overview");

// ==========================================
// NATIVE RUST EVENT LISTENER
// ==========================================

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
                            !["overview", "send"].includes(
                                state.page
                            )
                        ) {
                            go("send");
                        }

                        displayNativeSelection(
                            message.selection
                        );

                        toast(
                            "Native dropped file metadata selected. " +
                            "No bytes transmitted."
                        );
                    }
                } catch (error) {
                    toast(
                        "Invalid selection: " +
                        String(error)
                    );
                }
            });

            const info = await nativeBridge.appInfo();

            document.querySelector(".demo-label").title =
                info.name +
                " " +
                info.version +
                " · Rust bridge connected; transfer engine not ready";

            const selection =
                await nativeBridge.getSelection();

            if (selection) {
                displayNativeSelection(selection);
            }

        } catch (error) {
            toast(
                "Native bridge unavailable: " +
                String(error)
            );
        }
    })();
}