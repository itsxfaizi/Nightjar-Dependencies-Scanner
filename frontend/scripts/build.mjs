import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, readdir, rm, writeFile } from "node:fs/promises";
import { build } from "vite";

const version = JSON.parse(await readFile("package.json", "utf8"));
const manifest = "dist/.vite/nightjar-assets.json";
await rm(manifest, { force: true });
assert.equal(process.versions.node, version.engines.node, "Install the Node version in .nvmrc");
assert.equal(process.env.npm_config_user_agent?.split(" ")[0], `npm/${version.engines.npm}`, "Run npm run build with the pinned npm version");

const lock = JSON.parse(await readFile("package-lock.json", "utf8")).packages;
const installed = JSON.parse(await readFile("node_modules/.package-lock.json", "utf8")).packages;
for (const [name, entry] of Object.entries(installed)) {
  const expected = lock[name];
  assert.ok(expected, `Unexpected installed package ${name}; run npm ci`);
  for (const key of ["version", "resolved", "integrity"]) {
    assert.equal(entry[key], expected[key], `Unexpected ${key} for ${name}; run npm ci`);
  }
}

async function files(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const names = [];
  for (const entry of entries) {
    const name = directory + "/" + entry.name;
    if (entry.isDirectory()) names.push(...await files(name));
    else {
      assert.ok(entry.isFile(), `Non-regular frontend input: ${name}`);
      names.push(name);
    }
  }
  return names;
}

async function digests(names, prefix = "") {
  const result = {};
  for (const name of names.sort()) {
    result[name] = createHash("sha256").update(await readFile(prefix + name)).digest("hex");
  }
  return result;
}

// Keep the input inventory in sync with the Axum build script.
const inputs = [".npmrc", ".nvmrc", "package.json", "package-lock.json", "index.html",
  "tsconfig.json", "vite.config.ts", "scripts/build.mjs", ...await files("src"), ...await files("licenses")];
const sources = await digests(inputs);
await build();
assert.deepEqual(await digests(inputs), sources, "Frontend inputs changed during compilation");
const tailwind = await readFile("licenses/tailwindcss-MIT.txt", "utf8");
assert.equal(tailwind, await readFile("node_modules/tailwindcss/LICENSE", "utf8"));
const bundled = await readFile("dist/.vite/license.md", "utf8");
for (const name of ["react", "react-dom", "scheduler"]) {
  assert.ok(bundled.includes(`## ${name} - `), `Missing Vite license notice for ${name}`);
}
// Rolldown emits a CommonJS helper in the browser bundle. Retain its original notices too.
const rolldown = await readFile("node_modules/rolldown/LICENSE", "utf8");
const rolldownNotices = await readFile("node_modules/rolldown/THIRD-PARTY-LICENSE", "utf8");
assert.ok(rolldown.trim() && rolldownNotices.trim(), "Missing Rolldown redistribution notices");
await writeFile("dist/.vite/frontend-notices.txt", bundled + "\n## Tailwind CSS\n\n" + tailwind +
  "\n## Rolldown bundle helper\n\n" + rolldown + "\n## Rolldown upstream notices\n\n" + rolldownNotices);
const output = ["index.html", ".vite/frontend-notices.txt", ...(await files("dist/assets")).map(name => name.slice(5))];
await writeFile(manifest, JSON.stringify({ sources, output: await digests(output, "dist/") }, null, 2) + "\n");
