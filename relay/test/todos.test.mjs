import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// The to-do list as Lens changes it from the phone, on a scratch relay.

const relay = path.resolve(import.meta.dirname, "..");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-todos-test-"));
const port = 27000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const ago = (days) => new Date(Date.now() - days * 86400000).toISOString();
let child;

const ask = async (method, route, body) => {
  const response = await fetch(base + route, { method, headers: body ? { "content-type": "application/json" } : {}, body: body && JSON.stringify(body) });
  return { status: response.status, body: await response.json().catch(() => null) };
};
const list = async () => (await ask("GET", "/api/todos")).body;
const titles = async () => (await list()).todos.map((todo) => todo.title);

before(async () => {
  fs.writeFileSync(path.join(data, "todos.json"), JSON.stringify([
    { title: "Send the deck", due: null, from: "said", at: ago(1) }, { title: "Heard long ago", due: null, from: "said", at: ago(8) },
    { title: "Written long ago", due: null, from: "phone", at: ago(30) },
  ]));
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay, stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: data, GLASSES_ORCA: "/nonexistent", GLASSES_HERDR: "/nonexistent" },
  });
  let output = "";
  child.stdout.on("data", (chunk) => { output += chunk; });
  child.stderr.on("data", (chunk) => { output += chunk; });
  const deadline = Date.now() + 10_000;
  while (!output.includes("glasses relay on")) {
    if (child.exitCode !== null || Date.now() > deadline) throw new Error(`Relay did not start: ${output}`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
});

after(() => {
  child?.kill("SIGTERM");
  fs.rmSync(data, { recursive: true, force: true });
});

test("one written by hand is on the list and on the glasses' page, once, and does not go by itself after a week", async () => {
  assert.deepEqual(await titles(), ["Send the deck", "Written long ago"]);
  const made = await ask("POST", "/api/todos", { title: "  Buy \n milk ", due: "" });
  assert.equal(made.status, 200);
  assert.equal(made.body.todo.title, "Buy milk");
  assert.equal(made.body.todo.due, null);
  assert.match(made.body.todo.id, /^[0-9a-f]{16}$/);
  assert.equal((await ask("POST", "/api/todos", { title: "buy MILK" })).body.todo.id, made.body.todo.id);
  assert.deepEqual(await titles(), ["Send the deck", "Written long ago", "Buy milk"]);
  assert.equal((await list()).todos[2].id, made.body.todo.id);
  assert.ok((await ask("GET", "/api/glance")).body.todos.some((todo) => todo.title === "Buy milk"));
  for (const bad of [{}, { title: "  " }]) assert.equal((await ask("POST", "/api/todos", bad)).status, 400);
});

test("one that was done can be put back, with its time, and is then not among the done", async () => {
  const due = new Date(Date.now() + 3600000).toISOString();
  await ask("POST", "/api/todos", { title: "Call Sam", due });
  await ask("POST", "/api/todos/done", { title: "Call Sam" });
  let now = await list();
  assert.ok(!now.todos.some((todo) => todo.title === "Call Sam") && now.done.some((todo) => todo.title === "Call Sam"));
  await ask("POST", "/api/todos", { title: "Call Sam", due });
  now = await list();
  assert.equal(now.todos.find((todo) => todo.title === "Call Sam").due, due);
  assert.ok(!now.done.some((todo) => todo.title === "Call Sam"));
});

test("one is removed by its id without being done, and nothing else goes with it", async () => {
  const had = await list(), one = had.todos.find((todo) => todo.title === "Buy milk");
  assert.deepEqual((await ask("DELETE", `/api/todos/${one.id}`)).body, { left: had.todos.length - 1 });
  assert.deepEqual((await list()).todos, had.todos.filter((todo) => todo.id !== one.id));
  assert.deepEqual((await list()).done, had.done);
  for (const id of [one.id, "0".repeat(16), "nonsense", "..%2f"]) assert.equal((await ask("DELETE", `/api/todos/${id}`)).status, 404, id);
  assert.equal((await list()).todos.length, had.todos.length - 1);
});
