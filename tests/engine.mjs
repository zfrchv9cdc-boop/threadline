// Lets the tests call the Rust engine as if it were a module. Build it first: cargo build --example engine
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL("..", import.meta.url)), exe = process.platform === "win32" ? "engine.exe" : "engine";
export const program = process.env.THREADLINE_ENGINE || path.join(process.env.CARGO_TARGET_DIR || path.join(here, "target"), "debug", "examples", exe);
/** Runs several calls in one process. Each is ["name", ...arguments]. */
export function calls(list) {
  const r = spawnSync(program, { input: list.map((c) => JSON.stringify(c)).join("\n"), encoding: "utf8", maxBuffer: 1e8 });
  if (r.status !== 0) throw new Error(r.error?.message || r.stderr);
  return r.stdout.trimEnd().split("\n").map((l) => JSON.parse(l));
}
const call = (...c) => { const [r] = calls([c]); if ("error" in r) throw new Error(r.error); return r.ok; };
const make = (name) => (...a) => call(name, ...a);
export const [correcting, load, sync, confirm, refute, retire, undo, restore, recheck, pin, purge, save, explain, dismiss, verifyQuote, hasSecret, permanent] =
  ["correcting", "load", "sync", "confirm", "refute", "retire", "undo", "restore", "recheck", "pin", "purge", "save", "explain", "dismiss", "verifyQuote", "hasSecret", "permanent"].map(make);
export const recall = async (text, o = {}) => call("recall", text, { ...o, meaning: o.meaning ? Object.fromEntries(o.meaning) : undefined });
export const hook = async (input) => call("hook", input);
