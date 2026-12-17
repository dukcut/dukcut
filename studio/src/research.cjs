// Isolated browser, no debugging port, login profile or access to local pages.
const { spawn } = require("node:child_process");
const dns = require("node:dns").promises;
const fs = require("node:fs");
const net = require("node:net");
const source = new URL(process.argv[1]);
const denied = new net.BlockList();
for (const [ip, n] of [
  ["0.0.0.0", 8],
  ["10.0.0.0", 8],
  ["100.64.0.0", 10],
  ["127.0.0.0", 8],
  ["169.254.0.0", 16],
  ["172.16.0.0", 12],
  ["192.0.0.0", 24],
  ["192.168.0.0", 16],
  ["198.18.0.0", 15],
  ["224.0.0.0", 3],
])
  denied.addSubnet(ip, n);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let chrome;
async function inspect() {
  if (
    source.protocol !== "https:" ||
    source.port ||
    source.username ||
    source.password ||
    net.isIP(source.hostname) ||
    !/^[a-z0-9.-]+$/.test(source.hostname)
  )
    throw Error("Expected public HTTPS site");
  const { address } = await dns.lookup(source.hostname, { family: 4 });
  if (denied.check(address)) throw Error("Non-public host");
  chrome = spawn(
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    [
      "--headless",
      "--remote-debugging-pipe",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--disable-extensions",
      "--no-proxy-server",
      "--disable-quic",
      "--user-data-dir=" + process.cwd() + "/browser",
      "--host-resolver-rules=MAP " +
        source.hostname +
        " " +
        address +
        ", MAP * ~NOTFOUND",
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] },
  );
  const pending = new Map();
  let buffer = "",
    seq = 0,
    sessionId;
  chrome.stdio[4].setEncoding("utf8").on("data", (data) => {
    const lines = (buffer + data).split("\0");
    buffer = lines.pop();
    for (const line of lines) {
      const msg = JSON.parse(line);
      if (msg.method === "Fetch.requestPaused") {
        const { requestId, request } = msg.params;
        const allow =
          request.method === "GET" &&
          new URL(request.url).origin === source.origin;
        call(
          allow ? "Fetch.continueRequest" : "Fetch.failRequest",
          allow ? { requestId } : { requestId, errorReason: "BlockedByClient" },
        ).catch(() => {});
      }
      const callback = pending.get(msg.id);
      if (callback) {
        pending.delete(msg.id);
        callback(msg);
      }
    }
  });
  function call(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, (msg) =>
        msg.error ? reject(Error(msg.error.message)) : resolve(msg.result),
      );
      chrome.stdio[3].write(
        JSON.stringify({ id, method, params, sessionId }) + "\0",
      );
    });
  }
  const { targetId } = await call("Target.createTarget", {
    url: "about:blank",
  });
  sessionId = (await call("Target.attachToTarget", { targetId, flatten: true }))
    .sessionId;
  await call("Fetch.enable");
  await call("Browser.setDownloadBehavior", { behavior: "deny" });
  await call("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 800,
    deviceScaleFactor: 1,
    mobile: false,
  });
  const pages = [];
  let url = source.href;
  for (let i = 0; i < 2; i++) {
    const nav = await call("Page.navigate", { url });
    if (nav.errorText) break;
    await wait(1800);
    const expression = `(()=>{
    const links=[...document.links].filter(a=>a.origin===location.origin && a.pathname!==location.pathname && /project|proyecto|features|producto|docs|product|about|ejemplo|example|funciona/i.test(a.pathname)).map(a=>a.href).slice(0,6);
    const style=[...document.querySelectorAll('body,h1,h2,button,main a')].slice(0,12).map(e=>{
      const s=getComputedStyle(e);return [e.tagName,e.innerText.slice(0,70),s.fontFamily,s.fontSize,s.fontWeight,s.color,s.backgroundColor]});
    const examples=[...document.querySelectorAll('pre,code')].slice(0,10).map(e=>e.textContent.slice(0,350));
    const repositories=[...new Set([...document.links].filter(a=>['github.com','gitlab.com','codeberg.org'].includes(a.hostname)).map(a=>a.origin+a.pathname))].slice(0,8);
    const metadata=[...document.querySelectorAll('script[type="application/ld+json"]')].slice(0,2).map(e=>e.textContent.slice(0,900));
    return {examples,repositories,metadata,url:location.href,title:document.title,description:document.querySelector('meta[name=description]')?.content,text:document.body.innerText.slice(0,4500),links,style,structure:[...document.querySelectorAll('main section,header,main article')].slice(0,10).map(e=>[e.tagName,e.id,e.className.toString().slice(0,100)])};
   })()`;
    const page = (
      await call("Runtime.evaluate", { expression, returnByValue: true })
    ).result.value;
    if (
      !page?.text ||
      new URL(page.url).origin !== source.origin ||
      pages.some((p) => p.url === page.url)
    )
      break;
    const shot = await call("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(i + ".png", Buffer.from(shot.data, "base64"));
    pages.push(page);
    url = page.links.find((h) => !new URL(h).search);
    if (!url) break;
  }
  if (!pages.length) throw Error("No public page available");
  process.stdout.write(JSON.stringify(pages));
}
function finish(code) {
  chrome?.kill();
  process.exitCode = code;
}
const timer = setTimeout(() => {
  finish(1);
  process.exit(1);
}, 22000);
inspect()
  .then(
    () => finish(0),
    (e) => {
      console.error(e.message);
      finish(1);
    },
  )
  .finally(() => clearTimeout(timer));
