import { copyFile, mkdir, symlink } from "node:fs/promises";
import path from "node:path";
import { resolveNativeManifest } from "../scripts/native-build.mjs";

// Fixtures retain the source layout and its existing identity metadata.
// Never generate a materialization marker to stand in for a public export.
export async function stageSelectedCore(sourceRoot, fixtureNodeRoot) {
  const selected = await resolveNativeManifest(sourceRoot);
  const selectedCore = path.resolve(path.dirname(selected.manifestPath), "..", "..", "..");
  let coreRoot;
  if (selected.layout === "materialized-external") {
    await mkdir(path.join(fixtureNodeRoot, ".ait-external"), { recursive: true });
    coreRoot = path.join(fixtureNodeRoot, ".ait-external", "ait-core");
  } else {
    if (path.basename(fixtureNodeRoot) !== "ait-node") {
      throw new Error("public source fixtures require the ait-node subtree name");
    }
    const parent = path.dirname(fixtureNodeRoot);
    coreRoot = path.join(parent, "ait-core");
    for (const name of ["ait-monorepo-source.json", "ait-release-family.json"]) {
      await copyFile(path.join(sourceRoot, "..", name), path.join(parent, name));
    }
  }
  await symlink(selectedCore, coreRoot, "junction");
  return { layout: selected.layout, coreRoot };
}
