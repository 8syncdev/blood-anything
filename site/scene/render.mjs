// Renders every frame of index.html into fr/. Needs `npm i --no-save three@0.180.0` here and a Chromium browser in $BROWSER.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

mkdirSync("fr", { recursive: true });
let browser;
createServer(async (req, res) => {
  const path = req.url.split("?")[0];
  if (req.method === "POST") {
    // Any page open on this machine can post here; only the scene may write.
    if (req.headers.origin !== "http://127.0.0.1:8979") return res.writeHead(403).end();
    const name = path.slice("/f/".length);
    const parts = [];
    for await (const part of req) parts.push(part);
    res.end();
    if (name === "done") {
      browser.kill();
      process.exit();
    }
    if (/^\d{3}$/.test(name)) writeFileSync(`fr/${name}.png`, Buffer.concat(parts));
    return;
  }
  const file = path === "/" ? "/index.html" : path;
  if (file !== "/index.html" && !/^\/node_modules\/three\/[\w./-]+\.js$/.test(file)) return res.writeHead(404).end();
  res.setHeader("content-type", file.endsWith(".js") ? "text/javascript" : "text/html");
  res.end(readFileSync("." + file));
}).listen(8979, "127.0.0.1", () => {
  const profile = join(tmpdir(), "blood-anything-scene");
  browser = spawn(process.env.BROWSER, ["--headless=new", `--user-data-dir=${profile}`, "http://127.0.0.1:8979/"]);
});
