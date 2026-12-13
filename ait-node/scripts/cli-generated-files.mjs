// One scoped declaration for generated CLI consumers and source fixtures.
export const CLI_GENERATED_FILES = Object.freeze([
  { key: "controls", path: "lib/cli-control-metadata.json", scope: "runtime" },
  { key: "frontend", path: "src/terminal-generated.js", scope: "runtime" },
  { key: "handshake", path: "test/fixtures/native-ready-handshake.json", scope: "test" },
]);

export function cliGeneratedOutputs(contents, declaration = CLI_GENERATED_FILES) {
  const keys = declaration.map((entry) => entry.key);
  if (new Set(keys).size !== keys.length || new Set(declaration.map((entry) => entry.path)).size !== declaration.length
      || JSON.stringify([...keys].sort()) !== JSON.stringify(Object.keys(contents).sort())
      || declaration.some((entry) => !["runtime", "test"].includes(entry.scope))) {
    throw new Error("invalid generated CLI declaration: missing, duplicate or unknown output");
  }
  return declaration.map((entry) => [entry.path, contents[entry.key]]);
}
