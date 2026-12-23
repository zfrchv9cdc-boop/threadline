// Makes app/learned.json: what everyday messages have in common, and what sets corrections apart from them.
// Needs QMD: node tests/learn.mjs <folder of @tobilu/qmd>. It never reads samples/blind.json.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { CORRECTIONS, OTHERS } from "./samples/remarks.mjs";
import { MODEL, asMessage } from "../app/model.mjs";
import { correcting } from "./engine.mjs"; // build it first: cargo build --example engine

process.env.QMD_FORCE_CPU ??= "1";
const { LlamaCpp } = await import(pathToFileURL(path.join(path.resolve(process.argv[2]), "dist/llm.js"))), llm = new LlamaCpp({ embedModel: MODEL });
const dot = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * b[i]; return s; };
const vector = async (t) => { const v = (await llm.embed(asMessage(t))).embedding, n = Math.hypot(...v); return Float64Array.from(v, (x) => x / n); };
const sets = ["practice", "first", "final", "unseen"].map((n) => JSON.parse(fs.readFileSync(new URL(`samples/${n}.json`, import.meta.url))));
const more = JSON.parse(fs.readFileSync(new URL("samples/more-remarks.json", import.meta.url)));
const wrong = [...CORRECTIONS, ...more.wrong, ...sets.flatMap((s) => s.wrong)], fine = [...OTHERS, ...more.fine, ...sets.flatMap((s) => [...s.fine, ...s.nothing, ...s.find.map((x) => x[0])])];
const all = []; for (const [texts, y] of [[wrong, 1], [fine, 0]]) for (const text of texts) all.push({ text, y, plain: correcting(text), x: await vector(text) });

function learn(rows) { // logistic regression
  const size = rows[0].x.length, w = new Float64Array(size), speed = new Float64Array(size); let b = 0, bs = 0;
  for (let step = 0; step < 500; step++) {
    const g = new Float64Array(size); let gb = 0;
    for (const { x, y } of rows) { const e = (1 / (1 + Math.exp(-dot(w, x) - b)) - y) / rows.length; gb += e; for (let i = 0; i < size; i++) g[i] += e * x[i]; }
    for (let i = 0; i < size; i++) { speed[i] = 0.9 * speed[i] - 2 * (g[i] + 1e-4 * w[i]); w[i] += speed[i]; }
    bs = 0.9 * bs - 2 * gb; b += bs;
  }
  return { w, b };
}
// Each fifth is judged by what was learned from the other four. Two limits are chosen: one for any message, and a lower one for
// messages whose words already sound like a correction. Together they may take 2 in 100 of these difficult ordinary messages for corrections.
const judged = [];
for (let part = 0; part < 5; part++) { const m = learn(all.filter((_, i) => i % 5 !== part)); all.forEach((r, i) => { if (i % 5 === part) judged.push({ ...r, s: dot(m.w, r.x) + m.b }); }); }
const steps = Array.from({ length: 101 }, (_, i) => -5 + i / 10), count = (y, limit, plain) => judged.filter((r) => r.y === y && r.s > (r.plain ? plain : limit)).length;
let best = { hits: -1 };
for (const limit of steps) for (const plain of steps) if (plain <= limit && count(0, limit, plain) <= fine.length * 0.02) { const hits = count(1, limit, plain); if (hits > best.hits) best = { hits, limit, plain, misses: count(0, limit, plain) }; }
console.log(`Corrections noticed: ${best.hits} of ${wrong.length}. Ordinary messages taken for corrections: ${best.misses} of ${fine.length}. Limits ${best.limit.toFixed(1)} and ${best.plain.toFixed(1)}`);

const { w, b } = learn(all), usual = new Float64Array(w.length), everyday = all.filter((r) => OTHERS.includes(r.text)); for (const { x } of everyday) x.forEach((v, i) => { usual[i] += v / everyday.length; });
const pack = (v) => Buffer.from(Float32Array.from(v).buffer).toString("base64");
fs.writeFileSync(new URL("../app/learned.json", import.meta.url), JSON.stringify({ about: "Made by tests/learn.mjs from invented messages", model: MODEL, usual: pack(usual), correction: pack(w), limit: best.limit - b, plain: best.plain - b }) + "\n");
process.exit(0);
