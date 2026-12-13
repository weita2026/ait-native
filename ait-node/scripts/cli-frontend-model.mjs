// JavaScript validators for semantic scalar types not encoded by Clap's
// language-neutral integer/string categories. Labels, choices and relationships
// are always read from the selected parser inventory.
const VALIDATORS = {
  "branch cleanup": { limit: "usize" },
  blame: { line: "line", start: "line", end: "line", patchset: "patchset" },
  "remote recover-head": { jobs: "jobs" },
  "current-source-cache mark-building": { "source-mtime-ns": "u64" },
  "current-source-cache activate": { "source-mtime-ns": "u64", "owner-pid": "u32" },
  "current-source-cache prune": { now: "f64", "idle-ttl-seconds": "u64", "build-stale-seconds": "u64", "max-bytes": "u64" },
  "current-source-cache seed-canonical": { "core-source-mtime-ns": "u64" },
  "current-source-cache extension-fresh": { "source-mtime-ns": "u64" },
  "current-source-cache binary-fresh": { "source-mtime-ns": "u64" },
  "repo jobs": { "worker-job-index": "u32", limit: "jobLimit" },
  "config set": { "task-worktree-main-seed-ram-max-bytes": "i64", industry: "i64" },
  "team session ensure": { agent: "u32", role: "u32" },
  "commit diff": { "max-bytes": "positive" },
  "commit restore-lines": { line: "line", start: "line", end: "line" },
  "commit ancestry": { "max-depth": "positive", limit: "positive" },
  commit: { "#0": "authoring" },
  "patchset publish": { "#0": "work" },
  "patchset list": { "#0": "work" },
  "patchset show": { "#0": "patchset" },
  "patchset select": { "#0": "patchset" },
  "patchset ci-status": { "#0": "patchset" },
  "patchset rerun-ci": { "#0": "patchset" },
  "review team request": { patchset: "patchset" },
  "review team approve": { patchset: "patchset" },
  "review team request-changes": { patchset: "patchset" },
  "review team comment": { patchset: "patchset" },
  "review team defer": { patchset: "patchset" },
  "review task approve": { patchset: "review" },
  "review task request-changes": { patchset: "review" },
  "review task comment": { patchset: "review" },
  "review task defer": { patchset: "review" },
  "review code submit": { patchset: "patchset" },
  "attest put": { "#0": "patchset" },
  "attest show": { "#0": "patchset" },
  "policy eval": { "#0": "patchset" },
  "policy show": { "#0": "patchset" },
  "policy waive": { "#0": "patchset" },
  "worktree cleanup": { limit: "usize" },
  "workflow reconcile": { limit: "usize" },
};

const array = (value) => value === undefined ? [] : Array.isArray(value) ? value : [value];
const positional = (arg) => arg.index !== undefined;
const variadic = (arg) => /\.\./.test(arg.num_args ?? "") || positional(arg) && arg.action === "Append";

function argumentLabel(arg) {
  const name = arg.value_names?.[0] ?? arg.id.toUpperCase();
  if (positional(arg)) return `${arg.required ? `<${name}>` : `[${name}]`}${variadic(arg) ? "..." : ""}`;
  return `--${arg.long}${["SetTrue", "SetFalse", "Help", "Version"].includes(arg.action) ? "" : ` <${name}>`}`;
}

function usage(row, syntax, children) {
  const prefix = `ait${row.path.length > 1 ? ` ${row.path.slice(1).join(" ")}` : ""}`;
  if (row.kind === "help") return `Usage: ${prefix} [COMMAND]...`;
  const requiredGroups = syntax.groups.filter((group) => group.required);
  const grouped = new Set(requiredGroups.flatMap((group) => group.members));
  const args = syntax.args.filter((arg) => !arg.hidden && !grouped.has(arg.key));
  const flags = args.filter((arg) => !arg.key.startsWith("#"));
  const requiredFlags = flags.filter((arg) => arg.required).map((arg) => arg.label);
  const parts = [
    ...(flags.some((arg) => !arg.required) ? ["[OPTIONS]"] : []),
    ...requiredFlags,
    ...args.filter((arg) => arg.key.startsWith("#")).map((arg) => arg.label),
    ...requiredGroups.map((group) => `<${group.members.map((key) => syntax.args.find((arg) => arg.key === key).label).join("|")}>`),
  ];
  const hasChildren = children.some((child) => child.name !== "help" && !child.hidden);
  if (hasChildren && !row.facade) parts.push("<COMMAND>");
  let text = `Usage: ${prefix}${parts.length ? ` ${parts.join(" ")}` : ""}`;
  if (hasChildren && row.facade) text += `\n       ${prefix} <COMMAND>`;
  return text;
}

export function deriveCliFrontend(metadata) {
  const parser = {}, syntax = {}, scalars = {}, help = {};
  const seen = new Set();
  for (const row of metadata.commands) {
    const name = row.path.slice(1).join(" ");
    if (seen.has(name)) throw new Error(`duplicate Core parser path: ${name}`);
    seen.add(name);
    const args = row.args.filter((arg) => !["Help", "Version"].includes(arg.action));
    const ids = new Map(args.map((arg) => [arg.id, positional(arg) ? `#${arg.index - 1}` : arg.long]));
    if (ids.size !== args.length || [...ids.values()].some((key) => typeof key !== "string")) throw new Error(`invalid Core argument keys: ${name}`);
    for (const group of row.groups ?? []) ids.set(group.id, `@${group.id}`);
    const keyFor = (id) => {
      if (!ids.has(id)) throw new Error(`unknown Core argument reference: ${name}/${id}`);
      return ids.get(id);
    };
    const fields = args.map((arg) => ({
      key: keyFor(arg.id), label: argumentLabel(arg),
      ...(arg.required ? { required: true } : {}),
      ...(arg.hidden ? { hidden: true } : {}),
      ...(arg.conflicts ? { conflicts: array(arg.conflicts).map(keyFor) } : {}),
      ...(arg.requires ? { requires: array(arg.requires).map(keyFor) } : {}),
      ...(arg.required_unless_present ? { unless: array(arg.required_unless_present).map(keyFor) } : {}),
    }));
    syntax[name] = { args: fields, groups: (row.groups ?? []).map((group) => ({
      key: `@${group.id}`, members: group.args.map(keyFor), ...(group.required ? { required: true } : {}),
    })) };
    const declared = VALIDATORS[name] ?? {};
    for (const key of Object.keys(declared)) if (!fields.some((arg) => arg.key === key)) throw new Error(`JavaScript validator has no selected Core argument: ${name}/${key}`);
    const values = {};
    for (const arg of args) {
      const key = keyFor(arg.id);
      const choices = arg.possible_values?.map((value) => typeof value === "string" ? value : value.name);
      const kind = declared[key] ?? (choices?.length ? "choice" : arg.value_type === "path" ? "path" : undefined);
      if (kind) values[key] = { kind, label: argumentLabel(arg), ...(kind === "choice" ? { choices } : {}) };
    }
    if (Object.keys(values).length) scalars[name] = values;
    if (row.facade) {
      const positions = args.filter(positional).sort((a, b) => a.index - b.index);
      const options = Object.fromEntries(args.filter((arg) => !positional(arg)).map((arg) => [arg.long, {
        type: ["SetTrue", "SetFalse"].includes(arg.action) ? "boolean" : "string",
        ...(arg.short ? { short: arg.short } : {}),
        ...(arg.action === "Append" ? { multiple: true } : {}),
      }]));
      parser[name] = { options, positional: positions.map((arg) => arg.value_names?.[0] ?? arg.id.toUpperCase()),
        optionalPositionals: positions.filter((arg) => !arg.required).length,
        ...(positions.some(variadic) ? { variadic: true } : {}) };
    }
    const control = metadata.controls.help[name.replaceAll(" ", ".")]?.result.data;
    if (!control) throw new Error(`selected Core help is missing: ${name}`);
    const renderedUsage = usage(row, syntax[name], control.children);
    const render = (long) => {
      const description = (long ? row.long_about : undefined) ?? row.about ?? control.description ?? "";
      const options = row.args.filter((arg) => arg.long).map((arg) => `  ${argumentLabel(arg)}  ${(long ? arg.long_help : undefined) ?? arg.help ?? ""}`);
      return `${description ? `${description}\n\n` : ""}${renderedUsage}\n${options.length ? `\nOptions:\n${options.join("\n")}\n` : ""}`;
    };
    help[name] = [render(false), render(true)];
  }
  for (const name of Object.keys(VALIDATORS)) if (!seen.has(name)) throw new Error(`JavaScript validator has no selected Core path: ${name}`);
  return { parser, syntax, scalars, help };
}

export function renderCliFrontend(metadata, sourceSha256) {
  const data = deriveCliFrontend(metadata);
  const declarations = { PARSER_COMMANDS: data.parser, COMMAND_SYNTAX: data.syntax, SCALAR_ARGUMENTS: data.scalars, TERMINAL_HELP: data.help };
  return `// Generated by scripts/generate-cli-frontend.mjs from the selected Core parser inventory.\n// Do not edit; JavaScript operation handlers and independent expectations remain handwritten.\nexport const CLI_FRONTEND_SOURCE_SHA256 = ${JSON.stringify(sourceSha256)};\n`
    + Object.entries(declarations).map(([name, value]) => `export const ${name} = Object.freeze(${JSON.stringify(value, null, 2)});\n`).join("");
}
