// The meaning helper: keeps QMD's language model loaded so each message waits milliseconds, not seconds.
// Only used when you turned meaning search on. It reads your notes and answers two questions about a message;
// the program decides what to do with the answers. It uses the normal processor, listens on this computer only,
// and closes after 45 quiet minutes.
import net from "node:net";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { randomBytes, timingSafeEqual } from "node:crypto";
import { fileURLToPath, pathToFileURL } from "node:url";
import { MODEL, asMessage, asNote } from "./model.mjs";

const ROOT = path.join(os.homedir(), ".threadline");
const json = (f) => { try { return JSON.parse(fs.readFileSync(f, "utf8")); } catch { return null; } };
const STORE = process.env.THREADLINE_STORE || json(path.join(ROOT, "config.json"))?.notes || path.join(ROOT, "memory");
const notesNow = () => json(path.join(STORE, ".state", "state.json"))?.lessons || {};
process.umask(0o077); // on shared computers, only you can read what is written here
const INFO = path.join(STORE, ".state", "helper.json"), IDLE = Number(process.env.THREADLINE_HELPER_IDLE_MS || 45 * 60e3);
const HERE = path.dirname(fileURLToPath(import.meta.url)), version = () => { try { return ["helper.mjs", "model.mjs", "learned.json"].map((f) => fs.statSync(path.join(HERE, f)).mtimeMs).join(); } catch { return "gone"; } }; // changes when the program is updated or removed
function writeAtomic(file, text) {
  const tmp = `${file}.${process.pid}.${Math.random().toString(36).slice(2, 8)}.tmp`;
  fs.writeFileSync(tmp, text);
  for (let i = 0; ; i++) {
    try { return fs.renameSync(tmp, file); }
    catch (e) { if (i > 40) { fs.rmSync(tmp, { force: true }); throw e; } nap(10); } // Windows: a reader may hold the file
  }
}
const nap = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
const born = version(), token = randomBytes(24).toString("base64url");
fs.mkdirSync(path.dirname(INFO), { recursive: true });
const mine = () => { try { return JSON.parse(fs.readFileSync(INFO, "utf8")).pid === process.pid; } catch { return false; } };
const quit = () => { try { if (mine()) fs.rmSync(INFO); } catch {} process.exit(0); };
const preparing = process.argv[2] === "prepare";
if (!preparing) try { const old = JSON.parse(fs.readFileSync(INFO, "utf8")); process.kill(old.pid, 0); if (await alive(old.port)) process.exit(0); } catch {}
function alive(port) { return new Promise((ok) => { const c = net.connect(port, "127.0.0.1", () => { c.destroy(); ok(true); }); c.on("error", () => ok(false)); c.setTimeout(300, () => { c.destroy(); ok(false); }); }); }

async function openModel() {
  process.env.QMD_FORCE_CPU ??= "1"; // leaves the graphics card alone
  process.env.GGML_METAL_NO_RESIDENCY ??= "1"; // avoids a crash on closing on some Macs
  const q = await import(pathToFileURL(path.join(json(path.join(ROOT, "config.json"))?.qmd || "", "dist/llm.js")));
  // Always this model, on this computer. QMD can be set to use an online one, which would send your messages away.
  return new q.LlamaCpp({ embedModel: MODEL });
}
let model = null, ready = false, notes = new Map(), last = Date.now();
const unit = (v) => { const n = Math.hypot(...v); return Float32Array.from(v, (x) => x / n); };
const dot = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * b[i]; return s; };
const unpack = (text) => new Float32Array(Uint8Array.from(Buffer.from(text, "base64")).buffer);
let learned = null, usual, correction;
function prepare() { // without this file, or with one made for another model, words still work
  const l = JSON.parse(fs.readFileSync(path.join(HERE, "learned.json"), "utf8")); usual = unpack(l.usual); correction = unpack(l.correction);
  if (l.model !== MODEL || usual.length !== 768 || correction.length !== 768 || ![l.limit, l.plain].every(Number.isFinite)) throw new Error("learned.json does not fit");
  learned = l;
}
const embed = async (text) => unit((await model.embed(text)).embedding);
// Long messages: the start and the end usually carry the request.
const gist = (t) => (t.length <= 900 ? t : t.slice(0, 600) + "\n" + t.slice(-300));

if (preparing) { // used once by setup: loads the model, downloading it if needed
  model = await openModel(); await embed(asMessage("hello")); console.log("Meaning search is ready"); process.exit(0);
}

let learning = null;
const learn = () => (learning ||= (async () => {
  const want = new Map();
  for (const [slug, r] of Object.entries(notesNow())) if (["active", "candidate", "stale"].includes(r.status)) want.set(slug, [r.plain, r.title, ...(r.when || [])].filter(Boolean));
  for (const slug of notes.keys()) if (!want.has(slug)) notes.delete(slug);
  for (const [slug, texts] of want) {
    const key = texts.join("\n"); if (notes.get(slug)?.key === key) continue;
    const v = []; for (const t of texts) { const x = await embed(asNote(t)); v.push({ x, usual: dot(usual, x) }); }
    notes.set(slug, { key, v });
  }
})().catch(() => {}).finally(() => { learning = null; }));

const seen = { text: "", v: null };
const vector = async (text) => { if (seen.text !== text) { seen.v = await embed(asMessage(gist(text))); seen.text = text; } return seen.v; };
const quick = (p, other) => Promise.race([p.catch(() => other), new Promise((ok) => setTimeout(ok, 180, other))]);
const brain = {
  // How much closer the message is to a note than everyday messages are. Vague notes are a little like everything.
  // The best description counts most, but the others should agree.
  similar: (text) => quick((async () => { const v = await vector(text); return new Map([...notes].map(([slug, n]) => { const near = n.v.map(({ x, usual }) => dot(v, x) - usual); return [slug, Math.max(...near) + near.reduce((a, b) => a + b, 0) / near.length / 2]; })); })(), null),
  // `plain`: the words already sound like a correction, so less is needed. "No, that's perfect" is still not one.
  correction: (text, plain) => quick((async () => dot(await vector(text), correction) > (plain ? learned.plain : learned.limit))(), plain),
};

const server = net.createServer({ allowHalfOpen: true }, (c) => {
  const parts = []; let size = 0;
  c.on("error", () => {}); c.setTimeout(3000, () => c.destroy());
  c.on("data", (d) => { size += d.length; if (size > 4e6) c.destroy(); else parts.push(d); });
  c.on("end", async () => {
    try {
      const all = Buffer.concat(parts), cut = all.indexOf(10), given = all.subarray(0, cut), want = Buffer.from(token);
      if (given.length !== want.length || !timingSafeEqual(given, want)) return c.destroy();
      last = Date.now();
      const input = JSON.parse(all.subarray(cut + 1).toString("utf8"));
      const out = {};
      if (ready && input.similar) { const near = await brain.similar(input.similar); if (near) out.near = Object.fromEntries(near); }
      if (ready && input.correction) out.wrong = await brain.correction(input.correction, input.plain);
      c.end(JSON.stringify(out) + "\0");
    } catch { c.destroy(); }
    if (version() !== born) setTimeout(quit, 200); else if (ready) learn();
  });
});
server.listen(0, "127.0.0.1", async () => {
  writeAtomic(INFO, JSON.stringify({ port: server.address().port, token, pid: process.pid }));
  try {
    prepare(); model = await openModel();
    await learn(); ready = true;
  } catch { model = null; /* words still work */ }
});
setInterval(() => { if (Date.now() - last > IDLE || !mine()) quit(); }, Math.min(30e3, IDLE));
setInterval(() => { if (model) embed(asMessage("still here")).catch(() => {}); }, 4 * 60e3); // QMD unloads after 5 quiet minutes
