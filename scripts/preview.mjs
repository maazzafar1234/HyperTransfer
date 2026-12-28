import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

// ==========================================
// FRONTEND DIRECTORY
// ==========================================

const root = fileURLToPath(
    new URL("../frontend/", import.meta.url)
);

// ==========================================
// ALLOWED FRONTEND ROUTES
// ==========================================

const routes = new Map([
    ["/", ["index.html", "text/html"]],

    ["/index.html", ["index.html", "text/html"]],

    ["/style.css", ["style.css", "text/css"]],

    ["/app.js", ["app.js", "text/javascript"]],

    [
        "/native-bridge.js",
        ["native-bridge.js", "text/javascript"]
    ]
]);

// ==========================================
// SERVER CONFIGURATION
// ==========================================

const port = 5173;

// ==========================================
// CREATE LOCAL PREVIEW SERVER
// ==========================================

createServer(async (req, res) => {

    const pathname = new URL(
        req.url,
        "http://127.0.0.1"
    ).pathname;

    const route = routes.get(pathname);

    // Reject unsupported routes and methods
    if (
        !route ||
        !["GET", "HEAD"].includes(req.method ?? "")
    ) {
        res.writeHead(404);
        res.end("Not found");

        return;
    }

    try {

        const filePath = join(root, route[0]);

        const data = await readFile(filePath);

        res.writeHead(200, {
            "Content-Type": route[1] + "; charset=utf-8",
            "Cache-Control": "no-store"
        });

        res.end(
            req.method === "HEAD"
                ? undefined
                : data
        );

    } catch (error) {

        res.writeHead(500);

        res.end("Could not read frontend asset");
    }

}).listen(port, "127.0.0.1", () => {

    console.log(
        "HyperTransfer prototype: http://127.0.0.1:" + port
    );

});