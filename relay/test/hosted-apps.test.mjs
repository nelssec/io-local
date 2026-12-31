import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const relay = path.resolve(import.meta.dirname, "..");
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "glasses-hosted-apps-test-"));
const apps = path.join(scratch, "apps");
const port = 20000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
let child;

before(async () => {
  execFileSync(process.execPath, [path.join(relay, "../examples/hosted/pack.mjs"), apps]);
  fs.writeFileSync(path.join(scratch, "secret.rpk"), "not on the list");
  fs.symlinkSync(path.join(scratch, "secret.rpk"), path.join(apps, "link.rpk"));
  fs.writeFileSync(path.join(apps, "notes.txt"), "x");
  fs.writeFileSync(path.join(apps, "huge.rpk"), Buffer.alloc(4 * 1024 * 1024 + 1));
  child = spawn(process.execPath, ["server.mjs"], {
    cwd: relay, stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, GLASSES_RELAY_PORT: String(port), GLASSES_DATA_DIR: path.join(scratch, "data"), GLASSES_HOSTED_APPS: apps },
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
  fs.rmSync(scratch, { recursive: true, force: true });
});

test("the relay lists the packed apps and hands them over whole", async () => {
  const { apps: list } = await (await fetch(`${base}/api/hosted-apps`)).json();
  assert.deepEqual(list.map((app) => app.name), ["asteroids.rpk", "egg-timer.rpk", "home-control.rpk", "next-events.rpk", "rapp-counter.rpk", "stopwatch.rpk", "where-am-i.rpk"]);
  const response = await fetch(`${base}/api/hosted-apps/stopwatch.rpk`);
  assert.equal(response.status, 200);
  assert.ok(Buffer.from(await response.arrayBuffer()).equals(fs.readFileSync(path.join(apps, "stopwatch.rpk"))));
});

test("nothing that is not on the list is handed over", async () => {
  for (const name of ["notes.txt", "link.rpk", "huge.rpk", "..%2fsecret.rpk", "%2e%2e%2fsecret.rpk", "missing.rpk", "../secret.rpk"]) {
    const response = await fetch(`${base}/api/hosted-apps/${name}`);
    assert.equal(response.status, 404, name);
  }
});
