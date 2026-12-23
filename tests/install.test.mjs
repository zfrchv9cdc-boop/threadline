// Installs the built package into an empty, temporary home folder, uses it, and removes it again.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const dist = fileURLToPath(new URL("../dist", import.meta.url)), exe = process.platform === "win32" ? "threadline.exe" : "threadline";
const built = fs.readdirSync(dist, { withFileTypes: true }).find((d) => d.isDirectory() && fs.existsSync(path.join(dist, d.name, "bin", exe)));
assert.ok(built, "Run this first: cargo run --example package");
// The home folder is reached through a link, as some people's are. On macOS every temporary folder is.
const REAL = fs.mkdtempSync(path.join(os.tmpdir(), "thread line ")), H = REAL + " link"; fs.symlinkSync(REAL, H, "junction");
const root = path.join(H, ".threadline"), claude = path.join(H, ".claude"), settings = path.join(claude, "settings.json");
const env = { ...process.env, HOME: H, USERPROFILE: H, THREADLINE_NO_HELPER: "1" };
for (const k of ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_SESSION_ID", "CLAUDECODE"]) delete env[k];
const go = (program, args, input = "", more = {}) => spawnSync(program, args, { env: { ...env, ...more }, input, encoding: "utf8", timeout: 60000 });
const fresh = path.join(dist, built.name, "bin", exe), installed = path.join(root, "bin", exe);
const before = JSON.stringify({ model: "opus", hooks: { Stop: [{ hooks: [{ type: "command", command: "someone else's" }] }] }, theme: "dark" }, null, 4);
const talk = (id, text) => { const d = path.join(claude, "projects", "p"); fs.mkdirSync(d, { recursive: true }); fs.writeFileSync(path.join(d, id + ".jsonl"), JSON.stringify({ type: "user", origin: { kind: "human" }, cwd: path.join(H, "shop"), message: { content: text } })); };

test("a dry run changes nothing", () => {
  fs.mkdirSync(claude); fs.writeFileSync(settings, before);
  const r = go(fresh, ["setup", "--dry-run"]); assert.equal(r.status, 0, r.stderr); assert.match(r.stdout, /Nothing was changed/);
  assert.equal(fs.readFileSync(settings, "utf8"), before); assert.ok(!fs.existsSync(root));
});
test("settings it does not understand are left alone", () => {
  for (const bad of ["{ // a comment\n}", JSON.stringify({ autoMemoryDirectory: "~/mine" })]) {
    fs.writeFileSync(settings, bad); const r = go(fresh, ["setup"]);
    assert.equal(r.status, 1); assert.equal(fs.readFileSync(settings, "utf8"), bad); assert.ok(!fs.existsSync(root));
  }
  fs.writeFileSync(settings, before);
});
test("setup, and setup again over it", () => {
  for (let i = 0; i < 2; i++) { const r = go(fresh, ["setup"]); assert.equal(r.status, 0, r.stderr); }
  const s = JSON.parse(fs.readFileSync(settings)); assert.equal(s.theme, "dark"); assert.equal(s.hooks.Stop.length, 1); assert.equal(s.hooks.SessionStart.length, 2);
  const saved = fs.readdirSync(claude).filter((f) => f.includes("before-threadline")); assert.equal(saved.length, 1); assert.equal(fs.readFileSync(path.join(claude, saved[0]), "utf8"), before);
  const d = go(installed, ["doctor"]); assert.equal(d.status, 0, d.stdout + d.stderr); assert.match(d.stdout, /hooks: installed/); assert.match(d.stdout, /Claude Code uses it/);
  if (process.platform !== "win32") assert.equal(fs.statSync(path.join(root, "memory")).mode & 0o77, 0, "private to this account");
});
test("a note is learned, cleaned and recalled through the installed hooks", () => {
  const command = JSON.parse(fs.readFileSync(settings)).hooks.UserPromptSubmit[0].hooks[0].command;
  const hook = (o) => spawnSync(command, { shell: true, env, input: JSON.stringify({ session_id: "bbbbbbbb-2222", cwd: H, ...o }), encoding: "utf8", timeout: 60000 });
  const note = path.join(root, "memory", "invoices.md"); talk("aaaaaaaa-1111", "from now on export invoices as landscape PDF");
  hook({ hook_event_name: "UserPromptSubmit", prompt: "hello there" }); // this chat began before the note existed, so its start file lacks it
  fs.writeFileSync(note, `---\nname: invoices\ndescription: Export invoices as landscape PDF\nmetadata:\n  type: feedback\n  originSessionId: aaaaaaaa-1111\n  quote: from now on export invoices as landscape PDF\n---\n\nThe printer password: hunter2hunter2\n`);
  assert.match(hook({ hook_event_name: "PostToolUse", tool_input: { file_path: note } }).stdout, /was removed/); assert.ok(!fs.readFileSync(note, "utf8").includes("hunter2"));
  assert.equal(hook({ hook_event_name: "SessionEnd" }).status, 0);
  assert.match(hook({ hook_event_name: "UserPromptSubmit", prompt: "export the march invoices to pdf" }).stdout, /landscape/);
  assert.equal(hook({ hook_event_name: "UserPromptSubmit", prompt: "write a poem about autumn" }).stdout, "");
  assert.match(go(installed, ["search", "landscape", "invoices"]).stdout, /invoices \(confirmed\)/);
  assert.match(go(installed, ["pin", "invoices"], "", { CLAUDECODE: "1" }).stderr, /Only the user/);
});
test("the meaning helper wakes up, answers through the hook, and sleeps when removed", async () => {
  const config = path.join(root, "config.json"); fs.writeFileSync(config, JSON.stringify({ node: process.execPath, qmd: path.join(H, "no-such-qmd") })); // on, but without a model to load
  const awake = { ...env, THREADLINE_HELPER_IDLE_MS: "20000" }; delete awake.THREADLINE_NO_HELPER;
  const info = path.join(root, "memory", ".state", "helper.json"), wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
  const hook = (o) => spawnSync(installed, ["hook"], { env: awake, input: JSON.stringify({ session_id: "cccccccc-3333", cwd: H, ...o }), encoding: "utf8", timeout: 60000 });
  hook({ hook_event_name: "UserPromptSubmit", prompt: "hello there" }); for (let i = 0; i < 100 && !fs.existsSync(info); i++) await wait(100);
  const { pid } = JSON.parse(fs.readFileSync(info)); if (process.platform !== "win32") assert.equal(fs.statSync(info).mode & 0o77, 0, "its key is private");
  assert.match(go(installed, ["doctor"]).stdout, /helper: awake/);
  { const r = hook({ hook_event_name: "UserPromptSubmit", session_id: "dddddddd-4444", prompt: "export the march invoices to pdf" }); assert.equal(r.status, 0); }
  assert.ok(fs.existsSync(path.join(root, "memory", ".state", "sessions", "dddddddd-4444.json")));
  fs.rmSync(config); fs.rmSync(info, { force: true }); for (let i = 0; i < 300; i++) { try { process.kill(pid, 0); } catch { return; } await wait(100); } assert.fail("the helper is still running");
});
test("when the meaning helper does not answer, a plain correction is still noticed", async () => {
  const config = path.join(root, "config.json"), info = path.join(root, "memory", ".state", "helper.json"); let asked = 0;
  const silent = net.createServer((c) => { asked++; c.on("error", () => {}); c.on("data", () => {}); }); await new Promise((ok) => silent.listen(0, "127.0.0.1", ok));
  fs.writeFileSync(config, JSON.stringify({ node: process.execPath, qmd: path.join(H, "no-such-qmd") })); // meaning search on
  fs.writeFileSync(info, JSON.stringify({ port: silent.address().port, token: "t" }));
  const say = (id, prompt) => go(installed, ["hook"], JSON.stringify({ hook_event_name: "UserPromptSubmit", session_id: id, cwd: H, prompt })).stdout;
  for (const [id, prompt, noticed] of [["f1111111-6666", "you deleted the wrong folder", true], ["f2222222-7777", "add a chart to the report", false]]) {
    assert.ok(!say(id, "hello there").includes("correcting you"), "a first message corrects nothing");
    assert.equal(say(id, prompt).includes("may be correcting you"), noticed, prompt);
  }
  await new Promise((ok) => setTimeout(ok, 100)); assert.ok(asked > 0, "the helper was asked"); silent.close(); fs.rmSync(config); fs.rmSync(info);
});
test("everything but meaning search works without Node.js", () => {
  const bare = { ...env, PATH: "", Path: "" }, run = (args, input = "") => spawnSync(installed, args, { env: bare, input, encoding: "utf8" });
  const r = run(["doctor"]); assert.equal(r.status, 0, r.stderr); assert.match(r.stdout, /ok +notes/); assert.match(run(["search", "landscape", "invoices"]).stdout, /invoices/);
  // A chat from before the note existed, so the list Claude reads at the start did not hold it yet.
  fs.writeFileSync(path.join(root, "memory", ".state", "sessions", "eeeeeeee-5555.json"), JSON.stringify({ start: 1 }));
  assert.match(run(["hook"], JSON.stringify({ hook_event_name: "UserPromptSubmit", session_id: "eeeeeeee-5555", cwd: H, prompt: "export the march invoices to pdf" })).stdout, /landscape/);
});
test("the page: one-time address, private key, no outside requests", async () => {
  const c = spawn(installed, ["open", "--no-open"], { env: { ...env, THREADLINE_UI_IDLE_MS: "4000" } });
  const url = await new Promise((ok, no) => { let s = ""; c.stdout.on("data", (d) => { s += d; if (/#\S+\s/.test(s)) ok(s.trim()); }); c.on("close", () => no(new Error("page closed early"))); });
  const { origin, hash } = new URL(url), enter = (code) => fetch(origin + "/api/enter", { method: "POST", headers: { "x-ticket": code } });
  const page = await fetch(origin); assert.match(page.headers.get("content-security-policy"), /default-src 'none'/); assert.ok(!(await page.text()).includes(hash.slice(1)));
  assert.equal((await fetch(origin + "/api/data")).status, 401); assert.equal((await enter("guess")).status, 401);
  const { token } = await (await enter(hash.slice(1))).json(); assert.notEqual(token, hash.slice(1)); assert.equal((await enter(hash.slice(1))).status, 401, "works once");
  const h = { "x-token": token }; assert.equal((await fetch(origin + "/api/data", { headers: { ...h, origin: "http://evil.example" } })).status, 403);
  const long = await fetch(origin + "/api/do", { method: "POST", headers: h, body: "x".repeat(300000) }); assert.equal(long.status, 413); assert.match((await long.json()).error, /too long/);
  const { items } = await (await fetch(origin + "/api/data", { headers: h })).json(); assert.equal(items[0].slug, "invoices");
  await new Promise((ok) => c.on("close", ok));
});
// Opens the installed page, gives the steps a way to call it, and waits for it to close itself.
async function withPage(steps) {
  const c = spawn(installed, ["open", "--no-open"], { env: { ...env, THREADLINE_UI_IDLE_MS: "4000" } }), closed = new Promise((ok) => c.on("close", ok));
  const url = await new Promise((ok, no) => { let s = ""; c.stdout.on("data", (d) => { s += d; if (/#\S+\s/.test(s)) ok(s.trim()); }); c.on("close", () => no(new Error("page closed early"))); });
  const { origin, hash } = new URL(url), { token } = await (await fetch(origin + "/api/enter", { method: "POST", headers: { "x-ticket": hash.slice(1) } })).json();
  const call = async (route, body, headers = { "x-token": token }, method = body === undefined ? "GET" : "POST") => {
    const r = await fetch(origin + route, { method, headers, body: typeof body === "string" ? body : JSON.stringify(body) });
    return { status: r.status, body: await r.json().catch(() => null) };
  };
  try { await steps(call, token); } finally { await closed; } // setup cannot replace a program that is still running
}
const ROUTES = [["GET", "/api/stamp"], ["GET", "/api/helper"], ["POST", "/api/helper"], ["POST", "/api/pick"], ["POST", "/api/find"]];
test("the new routes are as private as the old ones, and say when there is no code helper", async () => {
  await withPage(async (call, token) => {
    for (const [method, route] of ROUTES) {
      const body = method === "POST" ? { folder: H, on: true } : undefined;
      assert.equal((await call(route, body, {}, method)).status, 401, route + " without the key");
      assert.equal((await call(route, body, { "x-token": "guess" }, method)).status, 401, route + " with a wrong key");
      assert.equal((await call(route, body, { "x-token": token, origin: "http://evil.example" }, method)).status, 403, route + " from another site");
      if (method === "POST") assert.equal((await call(route, "x".repeat(300000))).status, 413, route + " oversized");
    }
    const first = (await call("/api/stamp")).body.stamp; assert.match(first, /^[0-9a-f]{16}$/); assert.equal((await call("/api/stamp")).body.stamp, first);
    fs.appendFileSync(path.join(root, "memory", "invoices.md"), "\nOne more line.\n"); assert.notEqual((await call("/api/stamp")).body.stamp, first, "an edited note is noticed");
    assert.deepEqual((await call("/api/helper")).body, { installed: false, everywhere: false, projects: [] });
    for (const r of [await call("/api/helper", { folder: H, on: true }), await call("/api/pick", "")]) { assert.equal(r.status, 400); assert.match(r.body.error, /isn't installed/); }
    for (const ask of [{ text: "invoices" }, { text: "" }, "not json"]) assert.deepEqual((await call("/api/find", ask)).body, { on: false, near: null }, "without meaning search the page finds by words alone");
    assert.equal((await call("/api/helper", "not json")).status, 400);
  });
});
test("opening again joins the page that is running, unless an older version left it behind", async () => {
  const run = path.join(root, "memory", ".state", "ui.json");
  const start = () => { const c = spawn(installed, ["open", "--no-open"], { env: { ...env, THREADLINE_UI_IDLE_MS: "4000" } }), closed = new Promise((ok) => c.on("close", ok)); return new Promise((ok) => { let s = ""; c.stdout.on("data", (d) => { s += d; if (/#\S+\s/.test(s)) ok({ origin: new URL(s.trim()).origin, closed }); }); }); };
  const first = await start(), again = await start(); assert.equal(again.origin, first.origin, "the same version is joined"); await again.closed;
  fs.writeFileSync(run, JSON.stringify({ ...JSON.parse(fs.readFileSync(run)), build: "older" }));
  const next = await start(); assert.notEqual(next.origin, first.origin, "an older version is not joined"); assert.equal((await fetch(next.origin)).status, 200);
  await first.closed; await next.closed; // the older page sees that it was replaced, and closes
});
// The folder chooser is never opened here: it is a real window.
test("the code helper is switched through the folder named at setup", { skip: process.platform !== "win32" && "Serena's switch is a PowerShell script" }, async () => {
  const tools = path.join(H, "tools"), project = path.join(H, "shop"), mine = path.join(H, ".claude.json");
  for (const d of [path.join(tools, "bin"), path.join(tools, "serena-home"), project]) fs.mkdirSync(d, { recursive: true });
  assert.equal(go(fresh, ["setup", "--serena", tools]).status, 1, "a folder without Serena is refused");
  fs.writeFileSync(path.join(tools, "bin", "serena.exe"), "");
  const quoted = (s) => "'" + s.replaceAll("'", "''") + "'";
  fs.writeFileSync(path.join(tools, "serena-home", "serena.ps1"), "\ufeffparam($Action, $Project)\n$s = @{}; if ($Action -eq 'on') { $s = @{ serena = @{} } }\n[IO.File]::WriteAllText(" + quoted(mine) + ", (@{ projects = @{ $Project = @{ mcpServers = $s } } } | ConvertTo-Json -Depth 5))\n"); // no byte-order mark, as Claude writes it
  fs.writeFileSync(mine, JSON.stringify({ projects: { [project]: { mcpServers: { serena: {} } } } }));
  const r = go(fresh, ["setup", "--serena", tools]); assert.equal(r.status, 0, r.stderr); assert.match(r.stdout, /Code helper: +Serena/);
  await withPage(async (call) => {
    const { body } = await call("/api/helper"); assert.equal(body.installed, true); assert.deepEqual(body.projects.map((p) => [p.name, p.on]), [["shop", true]]);
    assert.equal((await call("/api/helper", { folder: path.join(H, "elsewhere"), on: true })).status, 400, "only offered folders can be switched");
    assert.equal((await call("/api/helper", { folder: project })).status, 400);
    const off = await call("/api/helper", { folder: body.projects[0].path, on: false }); assert.equal(off.status, 200, off.body.error); assert.ok(!off.body.projects.some((p) => p.on));
  });
});
test("remove keeps your notes unless you ask, and puts settings back", () => {
  let r = go(fresh, ["remove"]); assert.equal(r.status, 0, r.stderr);
  assert.deepEqual(JSON.parse(fs.readFileSync(settings)), JSON.parse(before)); assert.ok(!fs.existsSync(path.join(root, "app"))); assert.ok(fs.existsSync(path.join(root, "memory", "invoices.md")));
  assert.equal(fs.readdirSync(claude).filter((f) => f.includes("threadline")).length, 1, "only the copy from before setup"); assert.match(r.stdout, /Delete it if you do not need it/); assert.ok(!r.stdout.includes("\\\\?\\"));
  r = go(fresh, ["remove", "--erase-memories"]); assert.equal(r.status, 0, r.stderr); assert.ok(!fs.existsSync(root));
});
test("where there was nothing before, erasing leaves nothing behind", () => {
  fs.rmSync(claude, { recursive: true }); let r = go(fresh, ["setup"]); assert.equal(r.status, 0, r.stderr); go(fresh, ["search", "anything"]);
  assert.ok(!fs.readFileSync(path.join(root, "memory", "MEMORY.md"), "utf8").includes(built.name), "Claude is sent to the installed copy, not to the download");
  r = go(fresh, ["remove", "--erase-memories"]); assert.equal(r.status, 0, r.stderr); assert.ok(!fs.existsSync(root)); assert.deepEqual(fs.readdirSync(claude), []);
});
// A folder of notes that was there before Threadline. Nothing setup, remove or erase does may delete from it.
const note = "---\nname: tabs\ndescription: Indent with tabs\nmetadata:\n  type: feedback\n---\n\nIndent with tabs.\n";
const existing = (name) => { const d = path.join(H, name); fs.mkdirSync(d, { recursive: true }); fs.writeFileSync(path.join(d, "tabs.md"), note); fs.writeFileSync(path.join(d, "mine.txt"), "not a note"); return d; };
// Threadline may add details to a note while it is in use, so the text is checked here and the exact bytes around remove.
const intact = (d) => { assert.match(fs.readFileSync(path.join(d, "tabs.md"), "utf8"), /^---\nname: tabs\n[\s\S]*\nIndent with tabs\.\n$/); assert.equal(fs.readFileSync(path.join(d, "mine.txt"), "utf8"), "not a note"); };
const read = () => JSON.parse(fs.readFileSync(settings));
// Every file of the notes, not counting .state: Threadline's own helper and page files live and go there.
const snapshot = (d) => fs.readdirSync(d, { withFileTypes: true }).filter((f) => f.isFile()).map((f) => f.name).sort().map((f) => [f, fs.readFileSync(path.join(d, f), "utf8")]);
test("setup --notes uses your folder, and remove and erase never delete it", () => {
  const mine = existing("my notes");
  const spellings = ["~/my notes", "~/my notes/", mine, mine.replaceAll("\\", "/"), ...(process.platform === "win32" ? ["~\\my notes", mine.toUpperCase()] : [])];
  for (const spelled of spellings) {
    fs.mkdirSync(claude, { recursive: true }); fs.writeFileSync(settings, JSON.stringify({ autoMemoryDirectory: spelled }));
    let r = go(fresh, ["setup", "--notes", mine]); assert.equal(r.status, 0, spelled + r.stderr); assert.match(r.stdout, /never deletes it/);
    assert.equal(read().autoMemoryDirectory, spelled, "left as you wrote it");
    r = go(installed, ["doctor"]); assert.equal(r.status, 0, r.stdout + r.stderr); assert.match(r.stdout, /Claude Code uses it/);
    assert.match(go(installed, ["search", "indent", "tabs"]).stdout, /tabs/);
    r = go(fresh, ["setup"]); assert.equal(r.status, 0, r.stderr); assert.equal(read().autoMemoryDirectory, spelled, "setup again without --notes keeps your folder");
    assert.ok(!fs.existsSync(path.join(root, "memory")));
    for (const args of [["remove"], ["remove", "--erase-memories"]]) {
      r = go(fresh, ["setup", "--notes", mine]); assert.equal(r.status, 0, r.stderr);
      const kept = snapshot(mine); r = go(fresh, args); assert.equal(r.status, 0, r.stderr); intact(mine); assert.deepEqual(snapshot(mine), kept);
      assert.equal(read().autoMemoryDirectory, spelled, "it was there before setup"); assert.equal(read().hooks, undefined);
    }
    assert.match(r.stdout, /were not erased/); assert.ok(!fs.existsSync(root));
  }
});
test("setup --notes adds the setting when there was none, and remove takes it out again", () => {
  const mine = existing("other notes"); fs.rmSync(claude, { recursive: true, force: true });
  for (const erase of [[], ["--erase-memories"]]) {
    let r = go(fresh, ["setup", "--notes", "~/other notes"]); assert.equal(r.status, 0, r.stderr); assert.equal(read().autoMemoryDirectory, mine.replaceAll("\\", "/"));
    const kept = snapshot(mine); r = go(installed, ["remove", ...erase]); assert.equal(r.status, 0, r.stderr); intact(mine); assert.deepEqual(snapshot(mine), kept); assert.ok(!fs.existsSync(settings) || read().autoMemoryDirectory === undefined);
  }
});
test("setup --notes refuses what it cannot keep safe", () => {
  const mine = existing("third notes"), other = JSON.stringify({ autoMemoryDirectory: "~/elsewhere" });
  fs.mkdirSync(claude, { recursive: true });
  for (const [text, folder, why] of [[other, mine, /a folder you chose/], ["{}", path.join(H, "missing"), /already exists/], ["{}", path.join(mine, "tabs.md"), /already exists/], ["{}", path.join(root, "app"), /inside|already exists/]]) {
    fs.writeFileSync(settings, text); const r = go(fresh, ["setup", "--notes", folder]); assert.equal(r.status, 1); assert.match(r.stderr, why); assert.equal(fs.readFileSync(settings, "utf8"), text);
  }
  fs.mkdirSync(path.join(root, "app"), { recursive: true }); fs.writeFileSync(settings, "{}");
  const r = go(fresh, ["setup", "--notes", path.join(root, "app")]); assert.equal(r.status, 1); assert.match(r.stderr, /cannot be inside/);
  fs.rmSync(root, { recursive: true }); intact(mine);
});
test.after(() => { fs.unlinkSync(H); fs.rmSync(REAL, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); });
