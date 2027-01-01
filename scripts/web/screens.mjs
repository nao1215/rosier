// Serve only the release fixture, on loopback, for the lifetime of kago.
import {spawn} from "node:child_process";
import {createServer} from "node:http";
import {readFileSync} from "node:fs";

const files = new Map();
for (const [path, type] of [["index.html", "text/html"], ["rosier_web.js", "text/javascript"],
                            ["rosier_web_bg.wasm", "application/wasm"]]) {
    files.set("/" + path, [type, readFileSync(`${process.env.CARGO_TARGET_DIR || "target"}/web/${path}`)]);
}
const server = createServer((req, res) => {
    if (req.url === "/") return res.writeHead(200, {"Content-Type": "text/html"}).end("<title>Rosier</title>");
    const file = files.get(req.url);
    if (!file) return res.writeHead(404).end();
    res.writeHead(200, {"Content-Type": file[0]}).end(file[1]);
});
server.listen(0, "127.0.0.1", () => {
    const url = "http://127.0.0.1:" + server.address().port;
    const child = spawn("kago", process.argv.slice(2), {
        stdio: "inherit", env: {...process.env, ROSIER_URL: url},
    });
    child.on("exit", code => {
        server.close();
        process.exitCode = code ?? 1;
    });
});
