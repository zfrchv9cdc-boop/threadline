// How often are the right notes found, and corrections noticed? Needs QMD: node tests/meaning.eval.mjs <folder of @tobilu/qmd> [practice|first|final]
// Without a folder it measures words only. All notes and messages are invented. A small sample is a guide, not proof.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFile, spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const H = fs.mkdtempSync(path.join(os.tmpdir(), "threadline-eval-")), cache = process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache");
Object.assign(process.env, { HOME: H, USERPROFILE: H, XDG_CACHE_HOME: cache, THREADLINE_STORE: path.join(H, "store") });
const useQmd = process.argv[2] === "words" ? "" : process.argv[2]; fs.mkdirSync(path.join(H, ".threadline")); if (useQmd) fs.writeFileSync(path.join(H, ".threadline/config.json"), JSON.stringify({ qmd: path.resolve(useQmd) }));
const L = await import("./engine.mjs"), program = path.join(path.dirname(L.program), "..", process.platform === "win32" ? "threadline.exe" : "threadline");
const { notes, find, nothing, wrong, fine } = JSON.parse(fs.readFileSync(new URL(`samples/${process.argv[3] || "final"}.json`, import.meta.url))), names = {};
for (const [k, [title, ...when]] of Object.entries(notes)) { names[k] = L.save({ title, kind: "lesson" }); L.explain(names[k], "", "", when); }

const c = useQmd ? spawn(process.execPath, [fileURLToPath(new URL("../app/helper.mjs", import.meta.url))], { env: process.env, stdio: "ignore" }) : null, info = path.join(H, "store/.state/helper.json"), wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
// Goes through the program, exactly as Claude Code calls it.
const send = (o) => new Promise((ok) => { const p = execFile(program, ["hook"], { env: process.env }, (e, out) => ok(out)); p.stdin.end(JSON.stringify(o)); });
let n = 0; const times = [], say = async (prompt, first) => { const session_id = "eval-session-" + n++, o = { hook_event_name: "UserPromptSubmit", session_id, cwd: H }; if (!first) await send({ ...o, prompt: "hello" }); const t = performance.now(), r = await send({ ...o, prompt }); times.push(performance.now() - t); return r; };
while (c && !fs.existsSync(info)) await wait(50);
if (useQmd) for (let i = 0; !(await say("das ist falsch", false)).includes("correcting you"); i++) { if (i > 120) throw new Error("Meaning search did not start"); await wait(400); }
times.length = 0;
const show = (name, hits, all, misses) => console.log(`${name}: ${hits} of ${all}${misses.length ? "\n   " + misses.join("\n   ") : ""}`);
const score = async (name, list, test, showWhen) => { const odd = []; let hits = 0; for (const x of list) { const ok = await test(x); hits += ok; if (ok === showWhen) odd.push(Array.isArray(x) ? x[0] : x); } show(name, hits, list.length, odd); };
console.log(useQmd ? "With meaning search" : "Words only");
let others = 0;
await score("Right note found", find, async ([p, k]) => { const r = await say(p, true); others += (r.match(/\\n- /g) || []).length - r.includes(names[k]); return r.includes(names[k]); }, false);
console.log("Other notes shown with those messages: " + others);
await score("Notes shown for unrelated messages", nothing, async (p) => (await say(p, true)).includes("<memory>"), true);
await score("Corrections noticed", wrong, async (p) => (await say(p)).includes("correcting you"), false);
await score("Ordinary messages taken for corrections", fine, async (p) => (await say(p)).includes("correcting you"), true);
times.sort((a, b) => a - b); console.log(`Time per message, start to finish: middle ${times[times.length >> 1].toFixed(0)} ms, slowest ${times.at(-1).toFixed(0)} ms`);
c?.kill(); await wait(300); fs.rmSync(H, { recursive: true, force: true, maxRetries: 5 });
