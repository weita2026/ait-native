#!/usr/bin/env node

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const TIMEOUT_MS = 10 * 60 * 1000;
export const HEALTH_TIMEOUT_MS = 45 * 1000;
export const CLEANUP_TIMEOUT_MS = 30 * 1000;

function required(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is required`);
  return value;
}

export function samePath(left, right) {
  return path.win32.normalize(left).toLowerCase() === path.win32.normalize(right).toLowerCase();
}

function sha256(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

async function reservePort() {
  const server = net.createServer();
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(error => error ? reject(error) : resolve(port));
    });
  });
}

export function boundedProcess(command, args, { timeout = 15_000, spawnImpl = spawn } = {}) {
  return new Promise(resolve => {
    const startedAt = Date.now();
    let stdout = "";
    let stderr = "";
    let exit = null;
    let settled = false;
    const child = spawnImpl(command, args, {
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });
    const finish = (close = null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({
        pid: child.pid,
        stdout,
        stderr,
        exit,
        close,
        timed_out: false,
        elapsed_ms: Date.now() - startedAt,
      });
    };
    child.stdout?.on("data", chunk => {
      stdout += chunk.toString();
    });
    child.stderr?.on("data", chunk => {
      stderr += chunk.toString();
    });
    child.on("exit", (code, signal) => {
      exit = { code, signal };
    });
    child.on("error", error => {
      stderr += error.message;
    });
    child.on("close", (code, signal) => finish({ code, signal }));
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      child.kill();
      child.stdout?.destroy();
      child.stderr?.destroy();
      child.unref();
      resolve({
        pid: child.pid,
        stdout,
        stderr,
        exit,
        close: null,
        timed_out: true,
        elapsed_ms: Date.now() - startedAt,
      });
    }, timeout);
  });
}

export async function queryProcess(pid, expectedPath, run = boundedProcess) {
  const script =
    "try {" +
    `$p=Get-CimInstance Win32_Process -Filter "ProcessId = ${pid}" -ErrorAction Stop;` +
    "if($null -eq $p){" +
    "[ordered]@{query='absent'}|ConvertTo-Json -Compress" +
    "}else{" +
    "[ordered]@{query='found';pid=[int]$p.ProcessId;parent_pid=[int]$p.ParentProcessId;" +
    "executable_path=[string]$p.ExecutablePath;" +
    "started_at_utc_ticks=[string]($p.CreationDate.ToUniversalTime().Ticks)}|" +
    "ConvertTo-Json -Compress" +
    "}" +
    "}catch{" +
    "[ordered]@{query='error';message=$_.Exception.Message}|ConvertTo-Json -Compress" +
    "}";
  const result = await run(
    "powershell.exe",
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script],
    { timeout: 10_000 },
  );
  if (result.timed_out) return { query: "unknown", reason: "query_timeout" };
  if (result.close?.code !== 0) {
    return { query: "unknown", reason: "query_process_failed", result };
  }
  let value;
  try {
    value = JSON.parse(result.stdout);
  } catch {
    return { query: "unknown", reason: "query_result_invalid", result };
  }
  if (value?.query === "absent") return { query: "absent" };
  if (value?.query === "error") return { query: "unknown", reason: "query_error", message: value.message };
  if (value?.query !== "found" || !Number.isInteger(value.pid) ||
      typeof value.executable_path !== "string" ||
      !/^[1-9][0-9]+$/.test(value.started_at_utc_ticks ?? "")) {
    return { query: "unknown", reason: "query_result_incomplete", value };
  }
  return {
    ...value,
    query: "found",
    executable_matches: samePath(value.executable_path, expectedPath),
  };
}

export function readOwnedState(statePath, read = readFileSync) {
  if (!existsSync(statePath)) return { state: "missing" };
  try {
    const raw = read(statePath, "utf8");
    const value = JSON.parse(raw);
    const ticks = /"started_at_utc_ticks"\s*:\s*([1-9][0-9]*)/.exec(raw)?.[1];
    if (!Number.isInteger(value?.pid) || value.pid <= 0 ||
        typeof value.executable_path !== "string" ||
        !ticks) {
      return { state: "invalid", value };
    }
    return { state: "valid", value: { ...value, started_at_utc_ticks: ticks } };
  } catch (error) {
    return { state: "error", message: error.message };
  }
}

export function selectCleanupPid(markerPid, ownedState) {
  if (Number.isInteger(markerPid) && markerPid > 0) return { pid: markerPid, source: "start_marker" };
  if (ownedState?.state === "valid") return { pid: ownedState.value.pid, source: "package_owned_state" };
  return { pid: null, source: ownedState?.state ?? "unavailable" };
}

export function ownedInstanceMatches(identity, ownedState, expectedPath) {
  return identity?.query === "found" &&
    identity.executable_matches === true &&
    ownedState?.state === "valid" &&
    identity.pid === ownedState.value.pid &&
    samePath(ownedState.value.executable_path, expectedPath) &&
    identity.started_at_utc_ticks === ownedState.value.started_at_utc_ticks;
}

export async function boundedHealthRead(
  url,
  deadline,
  { fetchImpl = fetch, requestLimit = 2_000 } = {},
) {
  const remaining = deadline - Date.now();
  if (remaining <= 0) return { observed: true, ok: false, detail: "health_deadline_elapsed" };
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), Math.min(remaining, requestLimit));
  try {
    const response = await fetchImpl(url, { signal: controller.signal });
    const body = await response.arrayBuffer();
    return {
      observed: true,
      ok: response.ok,
      status: response.status,
      body_sha256: createHash("sha256").update(new Uint8Array(body)).digest("hex"),
    };
  } catch (error) {
    return {
      observed: true,
      ok: false,
      detail: error.name === "AbortError" ? "health_read_timeout" : error.message,
    };
  } finally {
    clearTimeout(timer);
  }
}

export async function runAssetTransport({
  assets,
  assetName,
  expectedSha256,
  install,
  readinessTimeout = HEALTH_TIMEOUT_MS,
  fetchImpl = fetch,
}) {
  const port = await reservePort();
  const code =
    "const http=require('http'),fs=require('fs'),path=require('path');" +
    "const root=path.resolve(process.argv[1]),port=Number(process.argv[2]);" +
    "http.createServer((req,res)=>{" +
    "let name;try{name=decodeURIComponent(new URL(req.url,'http://localhost').pathname.slice(1));}catch{res.writeHead(400).end();return;}" +
    "if(!name||path.basename(name)!==name){res.writeHead(404).end();return;}" +
    "const file=path.join(root,name);let stat;try{stat=fs.lstatSync(file);}catch{res.writeHead(404).end();return;}" +
    "if(!stat.isFile()||stat.isSymbolicLink()){res.writeHead(404).end();return;}" +
    "res.writeHead(200,{'Content-Length':stat.size});fs.createReadStream(file).pipe(res);" +
    `}).listen(${port},'127.0.0.1');`;
  const child = spawn(process.execPath, ["-e", code, assets, String(port)], {
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let stdout = "";
  let stderr = "";
  let closeResolve;
  const closePromise = new Promise(resolve => {
    closeResolve = resolve;
  });
  child.stdout.on("data", chunk => {
    stdout += chunk.toString();
  });
  child.stderr.on("data", chunk => {
    stderr += chunk.toString();
  });
  child.on("close", (exitCode, signal) => closeResolve({ exitCode, signal }));
  const baseUrl = `http://127.0.0.1:${port}`;
  let installResult = null;
  let failure = null;
  let evidence = null;
  let teardown = "unobserved";
  let readiness = null;
  let asset = null;
  try {
    const readinessDeadline = Date.now() + readinessTimeout;
    do {
      readiness = await boundedHealthRead(`${baseUrl}/SHA256SUMS`, readinessDeadline, { fetchImpl });
      if (readiness.ok) break;
      if (Date.now() < readinessDeadline) await new Promise(resolve => setTimeout(resolve, 250));
    } while (Date.now() < readinessDeadline);
    if (!readiness?.ok) throw new Error(`Node package transport readiness failed: ${readiness?.detail ?? "unobserved"}`);

    asset = await boundedHealthRead(
      `${baseUrl}/${encodeURIComponent(assetName)}`,
      Date.now() + readinessTimeout,
      { fetchImpl, requestLimit: readinessTimeout },
    );
    if (!asset.ok || asset.body_sha256 !== expectedSha256) {
      throw new Error(`Node package transport returned the wrong selected ZIP: ${asset.detail ?? asset.body_sha256}`);
    }
    installResult = await install(baseUrl);
    evidence = {
      base_url: baseUrl,
      selected_asset: assetName,
      selected_asset_sha256: asset.body_sha256,
      readiness,
      install: installResult,
      transport_stdout: stdout,
      transport_stderr: stderr,
    };
  } catch (error) {
    failure = error;
    installResult = error.installer_result ?? installResult;
  } finally {
    child.kill("SIGTERM");
    teardown = await boundedWait(closePromise, 10_000);
    if (teardown === "timeout") {
      child.kill("SIGKILL");
      child.stdout.destroy();
      child.stderr.destroy();
      child.unref();
    }
  }
  if (teardown === "timeout" && !failure) failure = new Error("Node package transport teardown timed out");
  if (failure) {
    failure.transport = {
      base_url: baseUrl,
      selected_asset: assetName,
      selected_asset_sha256: asset?.body_sha256 ?? null,
      readiness,
      failure_kind: failure.failure_kind ?? "transport",
      install: installResult,
      transport_stdout: stdout,
      transport_stderr: stderr,
      teardown,
    };
    throw failure;
  }
  return { ...evidence, teardown };
}

async function transportInstall() {
  const evidenceRoot = required("AIT_DIAGNOSTIC_EVIDENCE");
  const assets = required("AIT_DIAGNOSTIC_ASSETS");
  const assetName = required("AIT_DIAGNOSTIC_ZIP_NAME");
  const expectedSha256 = required("AIT_DIAGNOSTIC_ZIP_SHA256").toLowerCase();
  const installer = required("AIT_DIAGNOSTIC_INSTALLER_MANIFEST");
  const manifests = required("AIT_DIAGNOSTIC_MANIFESTS");
  const sourceUrl = required("AIT_DIAGNOSTIC_SOURCE_URL");
  const wingetCommand = process.env.AIT_DIAGNOSTIC_WINGET_COMMAND || "winget.exe";
  const wingetPrefix = process.env.AIT_DIAGNOSTIC_WINGET_PREFIX_JSON
    ? JSON.parse(process.env.AIT_DIAGNOSTIC_WINGET_PREFIX_JSON)
    : [];
  if (!Array.isArray(wingetPrefix) || wingetPrefix.some(value => typeof value !== "string")) {
    throw new Error("AIT_DIAGNOSTIC_WINGET_PREFIX_JSON must contain a string array");
  }
  mkdirSync(evidenceRoot, { recursive: true });
  let evidence = null;
  try {
    evidence = await runAssetTransport({
      assets,
      assetName,
      expectedSha256,
      install: async baseUrl => {
        const original = readFileSync(installer, "utf8");
        if (!original.includes(sourceUrl)) throw new Error("selected frozen installer URL is unavailable");
        writeFileSync(installer, original.replace(sourceUrl, `${baseUrl}/${encodeURIComponent(assetName)}`));
        const result = await boundedProcess(
          wingetCommand,
          [...wingetPrefix, "install", "--manifest", manifests, "--scope", "machine", "--disable-interactivity"],
          { timeout: TIMEOUT_MS },
        );
        if (result.timed_out || result.close?.code !== 0) {
          const error = new Error(
            `exact frozen WinGet install failed: timeout=${result.timed_out} exit=${result.close?.code}`,
          );
          error.failure_kind = "installer";
          error.installer_result = result;
          throw error;
        }
        return result;
      },
    });
    writeFileSync(path.join(evidenceRoot, "transport.json"), `${JSON.stringify({
      contract: "ait.release.winget-start-transport/v1",
      status: "pass",
      ...evidence,
    }, null, 2)}\n`);
  } catch (error) {
    writeFileSync(path.join(evidenceRoot, "transport.json"), `${JSON.stringify({
      contract: "ait.release.winget-start-transport/v1",
      status: "fail",
      error: { kind: error.failure_kind ?? "transport", message: error.message },
      transport: error.transport ?? null,
    }, null, 2)}\n`);
    throw error;
  }
}

async function boundedWait(promise, timeout) {
  let timer;
  return Promise.race([
    promise,
    new Promise(resolve => {
      timer = setTimeout(() => resolve("timeout"), timeout);
    }),
  ]).finally(() => clearTimeout(timer));
}

export async function drainOrRelease(child, closePromise, state, stamp, timeout = CLEANUP_TIMEOUT_MS) {
  const result = await boundedWait(closePromise, timeout);
  if (result !== "timeout") return { closed: true, released: false };
  const missing = [];
  if (state.controller.exit === null) missing.push("controller_exit");
  if (state.controller.stdout_eof === null) missing.push("stdout_eof");
  if (state.controller.stderr_eof === null) missing.push("stderr_eof");
  if (state.controller.close === null) missing.push("controller_close");
  stamp("observer_release", { missing });
  child.stdout?.destroy();
  child.stderr?.destroy();
  child.stdin?.destroy();
  child.removeAllListeners();
  child.unref();
  return { closed: false, released: true, missing };
}

async function main() {
  const evidenceRoot = required("AIT_DIAGNOSTIC_EVIDENCE");
  const serverAlias = required("AIT_DIAGNOSTIC_SERVER_ALIAS");
  const serverPath = required("AIT_DIAGNOSTIC_SERVER_PATH");
  const controllerPath = required("AIT_DIAGNOSTIC_CONTROLLER");
  const expectedControllerSha256 = required("AIT_DIAGNOSTIC_CONTROLLER_SHA256").toLowerCase();
  const expectedArchitecture = required("AIT_DIAGNOSTIC_ARCHITECTURE");
  const statePath = path.join(required("LOCALAPPDATA"), "AIT", "runtime", "ait-server-state.json");
  mkdirSync(evidenceRoot, { recursive: true });

  const events = [];
  let clockStart = null;
  const stamp = (event, details = {}) => {
    const epoch = Date.now();
    const row = {
      event,
      epoch_ms: epoch,
      elapsed_ms: clockStart === null ? null : epoch - clockStart,
      ...details,
    };
    events.push(row);
    return row;
  };
  const state = {
    contract: "ait.release.winget-start-diagnostic/v1",
    status: "observing",
    architecture: expectedArchitecture,
    timeout_ms: TIMEOUT_MS,
    health_timeout_ms: HEALTH_TIMEOUT_MS,
    invocation: null,
    frozen: {
      controller_path: controllerPath,
      controller_sha256: sha256(controllerPath),
      expected_controller_sha256: expectedControllerSha256,
      server_alias: serverAlias,
      server_path: serverPath,
      state_path: statePath,
    },
    controller: {
      pid: null,
      identity: { query: "pending" },
      exit: null,
      close: null,
      stdout_eof: null,
      stderr_eof: null,
    },
    server: {
      pid: null,
      pid_source: null,
      identity: { query: "unobserved" },
      health: { observed: false, ok: false, detail: "start marker unobserved" },
    },
    timeout: { occurred: false, at: null },
    cleanup: {
      owned_state: null,
      controller_kill: null,
      stop: null,
      server_kill: null,
      final_query: { query: "unobserved" },
      server_gone: { confirmed: null, reason: "cleanup not attempted" },
      error: null,
    },
    drain: null,
  };

  const invocationScript =
    `$link=Get-Item '${serverAlias}';` +
    "$serverPath=@($link.Target)[0];" +
    "if(-not $serverPath){$serverPath=$link.FullName}" +
    "elseif(-not [IO.Path]::IsPathRooted($serverPath)){$serverPath=Join-Path $link.DirectoryName $serverPath};" +
    "$ctl=Join-Path (Split-Path -Parent $serverPath) 'ait-server-control.ps1';" +
    "& $ctl start; if($LASTEXITCODE){exit $LASTEXITCODE}";
  const invocationArgs = [
    "-NoProfile",
    "-ExecutionPolicy",
    "Bypass",
    "-Command",
    invocationScript,
  ];
  state.invocation = { command: "powershell.exe", args: invocationArgs };
  if (state.frozen.controller_sha256 !== expectedControllerSha256) {
    throw new Error("installed controller changed before observation");
  }

  let stdout = "";
  let stderr = "";
  let healthPromise = null;
  let serverIdentityPromise = null;
  let closeResolve;
  const closePromise = new Promise(resolve => {
    closeResolve = resolve;
  });
  clockStart = Date.now();
  const deadline = clockStart + TIMEOUT_MS;
  let timeoutHandle;
  const timeoutPromise = new Promise(resolve => {
    timeoutHandle = setTimeout(() => {
      state.timeout = { occurred: true, at: stamp("outer_timeout") };
      resolve("timeout");
    }, Math.max(0, deadline - Date.now()));
  });
  const child = spawn("powershell.exe", invocationArgs, {
    stdio: ["pipe", "pipe", "pipe"],
    windowsHide: true,
  });
  child.stdin.end();
  state.controller.pid = child.pid;
  stamp("controller_spawn", { pid: child.pid });
  let controllerIdentityPromise;

  async function pollHealth() {
    const healthDeadline = Date.now() + HEALTH_TIMEOUT_MS;
    let result = { observed: true, ok: false, detail: "not attempted" };
    do {
      result = await boundedHealthRead("http://127.0.0.1:8088/healthz", healthDeadline);
      if (result.ok) break;
      if (Date.now() < healthDeadline) await new Promise(resolve => setTimeout(resolve, 500));
    } while (Date.now() < healthDeadline);
    state.server.health = { ...result, at: stamp(result.ok ? "health_ok" : "health_timeout", result) };
  }

  function observeStartMarker() {
    if (state.server.pid !== null) return;
    const match = stdout.match(/ait-server started: pid=(\d+) listen=127\.0\.0\.1:8088\b/);
    if (!match) return;
    state.server.pid = Number(match[1]);
    state.server.pid_source = "start_marker";
    stamp("start_marker", { server_pid: state.server.pid });
    serverIdentityPromise = queryProcess(state.server.pid, serverPath).then(identity => {
      state.server.identity = identity;
      stamp("server_identity", { identity });
    });
    healthPromise = pollHealth();
  }

  child.stdout.on("data", chunk => {
    stdout += chunk.toString();
    observeStartMarker();
  });
  child.stderr.on("data", chunk => {
    stderr += chunk.toString();
  });
  child.stdout.on("end", () => {
    state.controller.stdout_eof = stamp("stdout_eof");
  });
  child.stderr.on("end", () => {
    state.controller.stderr_eof = stamp("stderr_eof");
  });
  child.on("error", error => {
    stamp("controller_spawn_error", { code: error.code ?? null, message: error.message });
  });
  child.on("exit", (code, signal) => {
    state.controller.exit = stamp("controller_exit", { code, signal });
  });
  child.on("close", (code, signal) => {
    state.controller.close = stamp("controller_close", { code, signal });
    closeResolve("close");
  });
  const expectedPowerShell = path.join(
    required("SystemRoot"),
    "System32",
    "WindowsPowerShell",
    "v1.0",
    "powershell.exe",
  );
  controllerIdentityPromise = queryProcess(child.pid, expectedPowerShell).then(identity => {
    state.controller.identity = identity;
    stamp("controller_identity", { identity });
  });

  async function cleanup() {
    if (state.controller.exit === null) {
      state.cleanup.controller_kill = await boundedProcess(
        "taskkill.exe",
        ["/PID", String(child.pid), "/F"],
        { timeout: CLEANUP_TIMEOUT_MS },
      );
      stamp("controller_kill", { result: state.cleanup.controller_kill });
    }

    state.cleanup.owned_state = readOwnedState(statePath);
    const selected = selectCleanupPid(state.server.pid, state.cleanup.owned_state);
    state.server.pid = selected.pid;
    state.server.pid_source = selected.source;
    if (selected.pid === null) {
      state.cleanup.server_gone = {
        confirmed: null,
        reason: `no owned PID; state=${state.cleanup.owned_state.state}`,
      };
      stamp("server_cleanup_unresolved", state.cleanup.server_gone);
      return;
    }

    const before = await queryProcess(selected.pid, serverPath);
    stamp("server_cleanup_identity", { identity: before, source: selected.source });
    const stopScript = invocationScript.replace("& $ctl start", "& $ctl stop");
    state.cleanup.stop = await boundedProcess(
      "powershell.exe",
      ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", stopScript],
      { timeout: CLEANUP_TIMEOUT_MS },
    );
    stamp("controller_stop", { result: state.cleanup.stop });

    let remaining = await queryProcess(selected.pid, serverPath);
    if (ownedInstanceMatches(remaining, state.cleanup.owned_state, serverPath)) {
      state.cleanup.server_kill = await boundedProcess(
        "taskkill.exe",
        ["/PID", String(selected.pid), "/T", "/F"],
        { timeout: CLEANUP_TIMEOUT_MS },
      );
      stamp("server_kill", { result: state.cleanup.server_kill });
      remaining = await queryProcess(selected.pid, serverPath);
    } else if (remaining.query === "found") {
      state.cleanup.server_kill = {
        refused: true,
        reason: "server process instance does not match package-owned PID, path and creation time",
        identity: remaining,
        owned_state: state.cleanup.owned_state,
      };
      stamp("server_kill_refused", state.cleanup.server_kill);
    }
    state.cleanup.final_query = remaining;
    state.cleanup.server_gone = remaining.query === "absent"
      ? { confirmed: true, reason: "process query confirmed absence" }
      : remaining.query === "found"
        ? { confirmed: false, reason: "owned server remains active" }
        : { confirmed: null, reason: remaining.reason ?? "process query unknown" };
    stamp("server_cleanup_readback", {
      disposition: state.cleanup.server_gone,
      identity: remaining,
    });
  }

  let boundary = "observer_failure";
  try {
    boundary = await Promise.race([closePromise, timeoutPromise]);
    if (boundary === "close") clearTimeout(timeoutHandle);
    await controllerIdentityPromise;
    if (serverIdentityPromise) await boundedWait(serverIdentityPromise, 12_000);
    if (healthPromise) {
      await boundedWait(healthPromise, HEALTH_TIMEOUT_MS + 2_000);
    }
  } finally {
    try {
      await cleanup();
    } catch (error) {
      state.cleanup.error = { message: error.message, stack: error.stack };
      stamp("cleanup_error", state.cleanup.error);
    }
    try {
      state.drain = await drainOrRelease(child, closePromise, state, stamp);
    } catch (error) {
      state.drain = { error: error.message };
      stamp("drain_error", state.drain);
      child.stdout?.destroy();
      child.stderr?.destroy();
      child.stdin?.destroy();
      child.unref();
    }
    writeFileSync(path.join(evidenceRoot, "controller.stdout"), stdout);
    writeFileSync(path.join(evidenceRoot, "controller.stderr"), stderr);
    state.boundary = boundary;
    state.events = events;
    const complete =
      state.server.pid !== null &&
      state.server.identity.query === "found" &&
      state.server.identity.executable_matches === true &&
      state.server.health.observed === true &&
      state.controller.exit !== null &&
      state.controller.stdout_eof !== null &&
      state.controller.stderr_eof !== null &&
      state.cleanup.server_gone.confirmed === true;
    state.status = complete ? "complete" : "incomplete";
    writeFileSync(path.join(evidenceRoot, "observation.json"), `${JSON.stringify(state, null, 2)}\n`);
    if (!complete) process.exitCode = 1;
  }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const operation = process.argv[2] === "transport-install" ? transportInstall : main;
  operation().catch(error => {
    process.stderr.write(`${error.stack ?? error.message}\n`);
    process.exitCode = 1;
  });
}
