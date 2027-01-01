import {readFileSync} from "node:fs";
import {once} from "node:events";
import {setTimeout as delay} from "node:timers/promises";

// kago owns this profile. Only the page served for this run may receive IME input.
const port = readFileSync("profile/DevToolsActivePort", "utf8").split("\n")[0];
const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const page = pages.find(p => p.type === "page" && p.url.startsWith(process.env.ROSIER_URL + "/"));
const connection = new WebSocket(page.webSocketDebuggerUrl);
await once(connection, "open");
let id = 0;
async function send(method, params = {}) {
    connection.send(JSON.stringify({id: ++id, method, params}));
    for (;;) {
        const [event] = await once(connection, "message");
        const reply = JSON.parse(event.data);
        if (reply.id !== id) continue;
        if (reply.error) throw Error(reply.error.message);
        return reply.result;
    }
}
async function evaluate(expression) {
    return (await send("Runtime.evaluate", {expression, returnByValue: true})).result.value;
}
// A frame callback can precede presentation by over a second. During
// snapshot update kago waits for stillness, which the loading page also has.
// Probe the sky and water of the first thumbnail before approving the grid.
async function sample(y) {
    const clip = {x: 80, y, width: 4, height: 4, scale: 1};
    return (await send("Page.captureScreenshot", {clip})).data;
}

const [step, width, height] = process.argv.slice(2);
if (step === "load") {
    await send("Page.enable");
    await send("Page.addScriptToEvaluateOnNewDocument", {source: `
        const RealDate = Date;
        globalThis.Date = class extends RealDate {
            static now() { return 1798761600000; }
            constructor(...args) { super(...(args.length ? args : [Date.now()])); }
        };
    `});
    await send("Page.navigate", {url: process.env.ROSIER_URL + "/index.html"});
    while (!await evaluate('document.querySelector("#status")?.hidden')) await delay(100);
    const renderer = await evaluate(`(() => {
        const gl = document.querySelector("canvas").getContext("webgl2");
        return gl?.getParameter(gl.getExtension("WEBGL_debug_renderer_info").UNMASKED_RENDERER_WEBGL);
    })()`);
    if (!renderer?.includes("SwiftShader")) throw Error("Expected WebGL2 on SwiftShader");
    // The window can still be taking its size from kago when the page is up.
    const measure = () => evaluate('[innerWidth,innerHeight,devicePixelRatio,navigator.language, Date.now()]');
    const wrong = size => size[0] !== +width || size[1] !== +height;
    const settle = async () => {
        let size = await measure();
        for (let tries = 0; tries < 100 && wrong(size); tries++) {
            await delay(100);
            size = await measure();
        }
        return size;
    };
    let size = await settle();
    // Chrome that could not read the output's size at the start stays a window of its own, 780 by
    // 580 at 10, 10, in place of the kiosk's full screen. Going full screen again fills the output.
    if (wrong(size)) {
        const {windowId} = await send("Browser.getWindowForTarget");
        await send("Browser.setWindowBounds", {windowId, bounds: {windowState: "normal"}});
        await send("Browser.setWindowBounds", {windowId, bounds: {windowState: "fullscreen"}});
        size = await settle();
    }
    if (size[0] !== +width || size[1] !== +height || size[2] !== 1 ||
        size[3] !== "ja" || size[4] !== 1798761600000) throw Error("Unexpected viewport or locale " + size);
    while (await sample(80) === await sample(160)) await delay(100);
} else if (step === "commit") {
    await send("Input.insertText", {text: "夕日"});
} else {
    const {nodes} = await send("Accessibility.getFullAXTree");
    if (!nodes.some(n => n.role.value === "textbox" && n.properties.some(p => p.name === "focused" && p.value.value))) {
        throw Error("Missing focused textbox");
    }
    await send("Input.imeSetComposition", {text: step, selectionStart: step.length, selectionEnd: step.length});
}
connection.close();
