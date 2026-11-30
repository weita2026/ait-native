import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import { once } from "node:events";
import { spawn, spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import {
  boundedHealthRead,
  drainOrRelease,
  ownedInstanceMatches,
  queryProcess,
  readOwnedState,
  selectCleanupPid,
} from "./release_winget_start_diagnostic.mjs";

const root = process.argv[2] ? path.resolve(process.argv[2]) : path.resolve(import.meta.dirname, "..");
const workflowPath = path.join(root, ".github/workflows/ait-release-winget-start-diagnostic.yml");
const workflow = readFileSync(workflowPath, "utf8");
const observer = readFileSync(path.join(root, "ci/release_winget_start_diagnostic.mjs"), "utf8");

assert.match(workflow, /^  push:\n    branches:\n      - diag\/121-winget-start\n/m);
assert.doesNotMatch(workflow, /workflow_dispatch:|pull_request:|environment:|id-token:|contents: write|actions: write/);
assert.match(workflow, /^permissions:\n  contents: read\n  actions: read\n/m);
assert.match(workflow, /runner: windows-2025[\s\S]*target: x86_64-pc-windows-msvc/);
assert.match(workflow, /runner: windows-11-arm[\s\S]*target: aarch64-pc-windows-msvc/);
assert.match(workflow, /source_run_id = '46315008141'/);
assert.match(workflow, /source_artifact_id = '15333190591'/);
assert.match(workflow, /8f1eabc013e3b82a38306445e35a1dc1e30b3e0e946a2434b154f4846ec59910/g);
assert.match(workflow, /installed_controller_sha256 -ne \$preparation\.extracted_controller_sha256/);
assert.match(workflow, /node-version: "24\.5\.0"\n          check-latest: false/);
assert.match(workflow, /shell: powershell\n        run: \.\/ci\/release_winget_bootstrap\.ps1/);
assert.match(workflow, /\$node\.version -ne 'v24\.5\.0'/);
assert.doesNotMatch(workflow, /detachment|Start-Process.+ait-server-control/);

assert.match(observer, /const TIMEOUT_MS = 10 \* 60 \* 1000;/);
assert.match(observer, /stdio: \["pipe", "pipe", "pipe"\]/);
assert.match(observer, /child\.stdin\.end\(\)/);
for (const event of ["controller_exit", "stdout_eof", "stderr_eof", "outer_timeout", "health_ok", "controller_stop"]) {
  assert(observer.includes(`"${event}"`), `missing observer event ${event}`);
}
assert.match(observer, /server process instance does not match package-owned PID, path and creation time/);
assert.match(observer, /state\.timeout = \{ occurred: true/);
assert.match(observer, /state\.controller\.exit !== null/);

const stalledSockets = new Set();
const stalled = http.createServer((request, response) => {
  response.writeHead(200, { "content-type": "text/plain" });
  response.write("partial body");
});
stalled.on("connection", socket => {
  stalledSockets.add(socket);
  socket.on("close", () => stalledSockets.delete(socket));
});
stalled.listen(0, "127.0.0.1");
await once(stalled, "listening");
const stalledPort = stalled.address().port;
const healthStarted = Date.now();
const health = await boundedHealthRead(
  `http://127.0.0.1:${stalledPort}/healthz`,
  Date.now() + 150,
  { requestLimit: 100 },
);
assert.equal(health.ok, false);
assert.equal(health.detail, "health_read_timeout");
assert(Date.now() - healthStarted < 1_000, "stalled health body must remain bounded");
for (const socket of stalledSockets) socket.destroy();
stalled.close();
await once(stalled, "close");

const failedQuery = await queryProcess(42, "C:\\expected.exe", async () => ({ timed_out: true }));
assert.deepEqual(failedQuery, { query: "unknown", reason: "query_timeout" });
const absentQuery = await queryProcess(42, "C:\\expected.exe", async () => ({
  timed_out: false,
  close: { code: 0 },
  stdout: '{"query":"absent"}',
}));
assert.deepEqual(absentQuery, { query: "absent" });
const stateRoot = mkdtempSync(path.join(os.tmpdir(), "winget-start-state-"));
try {
  const statePath = path.join(stateRoot, "ait-server-state.json");
  writeFileSync(statePath, JSON.stringify({
    pid: 73,
    executable_path: "C:\\package\\ait-server.exe",
    started_at_utc_ticks: 638000000000000000,
  }));
  assert.deepEqual(
    selectCleanupPid(null, readOwnedState(statePath)),
    { pid: 73, source: "package_owned_state" },
  );
} finally {
  rmSync(stateRoot, { recursive: true });
}

const retainedFixture = `
  const { spawn } = require("node:child_process");
  setTimeout(() => {
    const child = spawn(process.execPath, ["-e", "setTimeout(() => {}, 15000)"],
      { detached: true, stdio: ["ignore", "inherit", "inherit"] });
    child.unref();
    console.error("holder=" + child.pid);
    console.log("started");
  }, 750);
`;
const synchronous = spawnSync(process.execPath, ["-e", retainedFixture], {
  encoding: "utf8",
  timeout: 5_000,
});
assert.equal(synchronous.status, 0);
assert.equal(synchronous.error?.code, "ETIMEDOUT");
assert.match(synchronous.stdout, /^started\r?\n$/);
const synchronousHolder = Number(/holder=(\d+)/.exec(synchronous.stderr)?.[1]);
assert(Number.isInteger(synchronousHolder));
try { process.kill(synchronousHolder); } catch (error) {
  if (error.code !== "ESRCH") throw error;
}

const retained = spawn(process.execPath, ["-e", retainedFixture], { stdio: ["ignore", "pipe", "pipe"] });
let retainedStderr = "";
retained.stderr.on("data", chunk => {
  retainedStderr += chunk;
});
let retainedClose;
const retainedClosePromise = new Promise(resolve => {
  retainedClose = resolve;
});
retained.on("close", () => retainedClose("close"));
await once(retained, "exit");
const retainedState = {
  controller: {
    exit: { code: 0 },
    stdout_eof: null,
    stderr_eof: null,
    close: null,
  },
};
const retainedEvents = [];
const released = await drainOrRelease(
  retained,
  retainedClosePromise,
  retainedState,
  (event, details) => retainedEvents.push({ event, ...details }),
  500,
);
assert.equal(released.released, true);
assert.deepEqual(released.missing.sort(), ["controller_close", "stderr_eof", "stdout_eof"]);
assert.equal(retainedEvents.at(-1).event, "observer_release");
const retainedHolder = Number(/holder=(\d+)/.exec(retainedStderr)?.[1]);
assert(Number.isInteger(retainedHolder));
try { process.kill(retainedHolder); } catch (error) {
  if (error.code !== "ESRCH") throw error;
}

const ownedState = {
  state: "valid",
  value: {
    pid: 73,
    executable_path: "C:\\package\\ait-server.exe",
    started_at_utc_ticks: "638000000000000000",
  },
};
assert.equal(ownedInstanceMatches({
  query: "found",
  pid: 73,
  executable_path: "C:\\package\\ait-server.exe",
  executable_matches: true,
  started_at_utc_ticks: "638000000000000000",
}, ownedState, "C:\\package\\ait-server.exe"), true);
assert.equal(ownedInstanceMatches({
  query: "found",
  pid: 73,
  executable_path: "C:\\package\\ait-server.exe",
  executable_matches: true,
  started_at_utc_ticks: "638000000000000001",
}, ownedState, "C:\\package\\ait-server.exe"), false);

function pushBranches(source) {
  const lines = source.split(/\r?\n/);
  const start = lines.findIndex(line => line === "  push:");
  if (start < 0) return null;
  const block = [];
  for (const line of lines.slice(start + 1)) {
    if (line.trim() && !line.startsWith("    ")) break;
    block.push(line);
  }
  const text = block.join("\n");
  const inline = /^\s{4}branches:\s*\[([^\]]*)\]/m.exec(text);
  if (inline) return inline[1].split(",").map(value => value.trim().replace(/^['"]|['"]$/g, ""));
  const branchLine = block.findIndex(line => /^\s{4}branches:\s*$/.test(line));
  if (branchLine < 0) return [];
  const branches = [];
  for (const line of block.slice(branchLine + 1)) {
    const match = /^\s{6}-\s*['"]?([^'"]+)['"]?\s*$/.exec(line);
    if (!match) break;
    branches.push(match[1]);
  }
  return branches;
}

function canPushBranch(source, branch) {
  const branches = pushBranches(source);
  if (branches === null) return false;
  if (branches.length === 0) return true;
  return branches.some(pattern => pattern === branch || /[*?![\]]/.test(pattern));
}

const matchingPushWorkflows = [];
for (const name of readdirSync(path.join(root, ".github/workflows"))) {
  if (!name.endsWith(".yml")) continue;
  const source = readFileSync(path.join(root, ".github/workflows", name), "utf8");
  if (canPushBranch(source, "diag/121-winget-start")) matchingPushWorkflows.push(name);
}
assert.deepEqual(matchingPushWorkflows, ["ait-release-winget-start-diagnostic.yml"]);

console.log("WinGet start diagnostic carrier isolation and observer contract: pass");
