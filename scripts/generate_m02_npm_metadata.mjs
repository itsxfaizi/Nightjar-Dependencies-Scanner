#!/usr/bin/env node
// Generate the pinned M02/M04 npm metadata from a package-lock.json.
//
// Pinned inputs:
//   Node.js v22.20.0
//   @npmcli/arborist 9.9.4 (the Arborist shipped by npm 11.21.3)
//
// The output is 2-space pretty JSON with no trailing newline. Entry order is
// the package-lock.json "packages" key order. Edge order is the lockfile's
// dependencies, then optionalDependencies, then peerDependencies order. This
// reproduces the corrected corpus metadata SHA-256:
//   8219e64f27b088f17b5d1aaf04c21ffc3d8c4a9c7bd03a37903e0b5f7c6ee5a9
//
// Usage: node generate_m02_npm_metadata.mjs <npm-dir> <metadata.json>

import fs from "node:fs";
import path from "node:path";
import { Arborist } from "@npmcli/arborist";

const npmDir = path.resolve(process.argv[2] ?? "npm");
const out = path.resolve(process.argv[3] ?? path.join(npmDir, "metadata.json"));
const lockPath = path.join(npmDir, "package-lock.json");

const lock = JSON.parse(fs.readFileSync(lockPath, "utf8"));
if (lock.lockfileVersion !== 3) {
  console.error(`unsupported lockfileVersion ${lock.lockfileVersion}`);
  process.exit(1);
}

const arb = new Arborist({ path: npmDir, offline: true });
const tree = await arb.loadVirtual();
const byLocation = new Map();
for (const node of tree.inventory.values()) byLocation.set(node.location, node);

const records = Object.keys(lock.packages).map((loc) => {
  const node = byLocation.get(loc);
  if (!node) throw new Error(`Arborist has no virtual node for ${loc}`);
  const entry = lock.packages[loc] ?? {};
  const depNames = [
    ...Object.keys(entry.dependencies ?? {}),
    ...Object.keys(entry.optionalDependencies ?? {}),
    ...Object.keys(entry.peerDependencies ?? {}),
  ];
  const edges = depNames.map((name) => {
    const edge = node.edgesOut.get(name);
    return [name, edge?.to?.location ?? null];
  });
  return {
    path: loc,
    name: node.package?.name ?? null,
    version: node.version ?? null,
    target: node.isLink ? node.target.location : null,
    edges,
  };
});

fs.writeFileSync(out, JSON.stringify(records, null, 2));
