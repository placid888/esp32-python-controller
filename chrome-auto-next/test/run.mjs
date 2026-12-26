// SECS、OUT、SIZE、JS（第 8 秒在網頁裡執行）用環境變數給
// 用另一個空白設定檔開無頭 Chrome，裝上擴充功能測試。
//   node test/run.mjs           假網頁：行為測試
//   node test/run.mjs live 網址  真的網站：看會不會換下一部，並存截圖
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const EXT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const CHROME = process.env.CHROME || "C:/Program Files/Google/Chrome/Application/chrome.exe";
const dir = mkdtempSync(join(tmpdir(), "auto-next-"));
const size = process.env.SIZE || "1024,600";
const p = spawn(CHROME, ["--headless=new", "--remote-debugging-pipe", "--enable-unsafe-extension-debugging", `--user-data-dir=${dir}`, "--no-first-run", "--mute-audio",
  "--autoplay-policy=no-user-gesture-required", `--window-size=${size}`, "--lang=zh-TW", "about:blank"], { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
let n = 0, buf = "";
const wait = new Map(), on = [];
p.stdio[4].on("data", (d) => {
  buf += d;
  for (let i; (i = buf.indexOf("\0")) >= 0; buf = buf.slice(i + 1)) {
    const m = JSON.parse(buf.slice(0, i));
    if (m.id) { const w = wait.get(m.id); wait.delete(m.id); m.error ? w[1](new Error(JSON.stringify(m.error))) : w[0](m.result); }
    else on.forEach((f) => f(m));
  }
});
const send = (method, params = {}, sessionId) => new Promise((ok, no) => { wait.set(++n, [ok, no]); p.stdio[3].write(JSON.stringify({ id: n, method, params, sessionId }) + "\0"); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function wav(sec) {
  const rate = 8000, len = rate * sec, b = Buffer.alloc(44 + len, 128);
  b.write("RIFF", 0); b.writeUInt32LE(36 + len, 4); b.write("WAVEfmt ", 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24); b.writeUInt32LE(rate, 28); b.writeUInt16LE(1, 32); b.writeUInt16LE(8, 34); b.write("data", 36); b.writeUInt32LE(len, 40);
  return "data:audio/wav;base64," + b.toString("base64");
}
// 假的 Shorts：nav＝有下一部按鈕、keys＝聽方向鍵、wheel＝都沒有
const page = (how) => `<!doctype html><body style="margin:0"><input id=t><video id=v muted loop autoplay style="width:300px;height:400px;background:#345" src="${wav(3)}"></video>
<div id="navigation-button-down">${how === "nav" ? "<button onclick=go()>v</button>" : ""}</div>
<script>window.count=0;function go(){count++;history.pushState(0,"","/shorts/n"+count);v.currentTime=0;v.play()}
${how === "keys" ? 'addEventListener("keydown",e=>{if(e.keyCode===40)go()})' : ""}</script>`;

let code = 0;
try {
  await send("Extensions.loadUnpacked", { path: EXT });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId: s } = await send("Target.attachToTarget", { targetId, flatten: true });
  const js = async (e) => (await send("Runtime.evaluate", { expression: e, awaitPromise: true, returnByValue: true }, s)).result.value;
  const press = () => js(`document.querySelector("#auto-next-host").shadowRoot.querySelector("button").click()`);
  const label = () => js(`document.querySelector("#auto-next-host")?.shadowRoot.querySelector("button").textContent.trim()`);
  await send("Page.enable", {}, s);
  const shot = async (f) => writeFileSync(f, Buffer.from((await send("Page.captureScreenshot", { format: "png" }, s)).data, "base64"));

  if (process.argv[2] === "live") {
    await send("Page.navigate", { url: process.argv[3] }, s);
    const secs = +(process.env.SECS || 60), out = process.env.OUT || ".";
    let was = "";
    for (let i = 0; i < secs; i++) {
      await sleep(1000);
      if (i === 8 && process.env.JS) console.log("JS", await js(process.env.JS));   // 例如直接跳到影片結尾
      const now = await js(`(()=>{const v=[...document.querySelectorAll("video")].sort((a,b)=>b.getBoundingClientRect().height-a.getBoundingClientRect().height)[0];return location.href+"　"+(v?v.currentTime.toFixed(1)+" / "+v.duration.toFixed(1)+(v.paused?" 暫停":""):"沒有影片")})()`);
      const u = now.split("　")[0];
      if (u !== was || i % 10 === 0) console.log(i, now, await label());
      if (u !== was) { was = u; await shot(join(out, `live_${i}.png`)); }
    }
    await shot(join(out, "live_end.png"));
  } else {
    let how = "nav";
    on.push((m) => {
      if (m.method === "Fetch.requestPaused") send("Fetch.fulfillRequest", { requestId: m.params.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: "text/html; charset=utf-8" }], body: Buffer.from(page(how)).toString("base64") }, s);
    });
    await send("Fetch.enable", { patterns: [{ urlPattern: "https://*" }] }, s);
    const open = async (h, path = "/shorts/a") => { how = h; await send("Page.navigate", { url: "https://www.youtube.com" + path }, s); await sleep(700); };
    const check = (name, ok, got) => { console.log(ok ? "通過" : "失敗", name, ok ? "" : got); if (!ok) code = 1; };
    const count = () => js("count");

    await open("nav"); await sleep(6500);
    let c = await count(); check("播完按下一部按鈕，一部只跳一次", c === 2, c);
    await press(); await sleep(4000);
    let d = await count(); check("關掉就不跳", d - c <= 1 && (await label()).endsWith("關"), [c, d, await label()]);
    const e = await count(); await sleep(3500); check("關掉後一直不跳", (await count()) === e, await count());
    await open("nav"); check("重新整理還記得是關的", (await label()).endsWith("關"), await label());
    await press(); await js("t.focus()"); await sleep(4500); check("打字時不跳", (await count()) === 0, await count());
    await js("t.blur()"); await sleep(3800); check("打完字繼續跳", (await count()) >= 1, await count());
    await open("keys"); await sleep(4000); check("沒有按鈕就用方向鍵", (await count()) === 1, await count());
    await open("nav"); await js("v.pause()"); await js("v.currentTime=2.9"); await sleep(1500); check("暫停時不跳", (await count()) === 0, await count());
    await open("wheel"); await sleep(6200); const l = await label(); check("換不了會說明，也不會一直試", l === "沒有下一部了", l);
    await open("nav"); await js("v.loop=false;window.go=()=>{count++;history.pushState(0,'','/shorts/n'+count)}"); await sleep(7000);
    check("換頁了但新影片還沒載入，不連跳", (await count()) === 1, await count());
    await open("nav", "/watch"); await sleep(4500);
    check("一般影片頁不作用", (await count()) === 0 && await js(`document.querySelector("#auto-next-host").shadowRoot.querySelector("button").hidden`), await count());
  }
} catch (e) { console.error(e); code = 1; }
p.kill();
await sleep(800);
try { rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch {}
process.exit(code);
