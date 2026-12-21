import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const strictSemver = /^\d+\.\d+\.\d+$/u;

function readText(rootDir, file) {
  return readFileSync(join(rootDir, file), "utf8");
}

function workspacePackageVersion(text) {
  let inWorkspacePackage = false;
  for (const raw of text.split(/\r?\n/u)) {
    const line = raw.trim();
    if (line.startsWith("[")) {
      inWorkspacePackage = line === "[workspace.package]";
      continue;
    }
    const match = /^version\s*=\s*"([^"]*)"/u.exec(line);
    if (inWorkspacePackage && match) return match[1];
  }
  return null;
}

function workspaceMembers(text) {
  const match = /^members\s*=\s*\[([^\]]*)\]/mu.exec(text);
  if (!match) return [];
  return [...match[1].matchAll(/"([^"]+)"/gu)].map((entry) => entry[1]);
}

function lockVersions(rootDir, names) {
  const text = readText(rootDir, "Cargo.lock");
  const found = new Map();
  let tracked = null;
  for (const raw of text.split(/\r?\n/u)) {
    const line = raw.trim();
    if (line === "[[package]]") {
      tracked = null;
      continue;
    }
    const name = /^name\s*=\s*"([^"]*)"/u.exec(line);
    if (name) {
      tracked = names.has(name[1]) ? name[1] : null;
      continue;
    }
    if (tracked !== null) {
      const version = /^version\s*=\s*"([^"]*)"/u.exec(line);
      if (version) {
        found.set(tracked, version[1]);
        tracked = null;
      }
    }
  }
  const missing = [...names].filter((name) => !found.has(name));
  if (missing.length > 0)
    throw new Error(
      `Version mismatch: Cargo.lock is missing workspace package ${missing.join(", ")}`,
    );
  return found;
}

/**
 * Verify package.json, the Cargo workspace, tauri.conf.json and Cargo.lock
 * all declare exactly the same strict SemVer version. Throws on any mismatch.
 */
export function checkVersions(rootDir, expected) {
  const entries = [];
  const pkg = JSON.parse(readText(rootDir, "package.json"));
  entries.push(["package.json", pkg.version]);
  const cargoText = readText(rootDir, "Cargo.toml");
  entries.push(["Cargo.toml", workspacePackageVersion(cargoText)]);
  const lockNames = new Set(["sandbox-desktop"]);
  for (const entry of workspaceMembers(cargoText)) {
    // Cargo workspace members always use forward slashes; normalize backslash
    // variants so lookups and error messages stay platform-independent.
    const member = entry.replaceAll("\\", "/");
    const manifest = readText(rootDir, join(member, "Cargo.toml"));
    if (!/^\s*version\.workspace\s*=\s*true$/mu.test(manifest))
      throw new Error(
        `Version mismatch: ${member}/Cargo.toml does not declare version.workspace = true`,
      );
    if (member.startsWith("crates/")) {
      const name = /^name\s*=\s*"([^"]+)"/mu.exec(manifest);
      if (name) lockNames.add(name[1]);
    }
  }
  const tauri = JSON.parse(
    readText(rootDir, join("src-tauri", "tauri.conf.json")),
  );
  entries.push(["src-tauri/tauri.conf.json", tauri.version]);
  for (const [file, version] of entries)
    if (typeof version !== "string" || !strictSemver.test(version))
      throw new Error(
        `Version mismatch: ${file} does not declare strict SemVer (found ${JSON.stringify(version)})`,
      );
  const distinct = [...new Set(entries.map(([, version]) => version))];
  if (distinct.length > 1)
    throw new Error(
      `Version mismatch: ${entries.map(([file, version]) => `${file}=${version}`).join(", ")}`,
    );
  const version = distinct[0];
  for (const [name, locked] of lockVersions(rootDir, lockNames))
    if (!strictSemver.test(locked) || locked !== version)
      throw new Error(
        `Version mismatch: Cargo.lock package ${name}=${JSON.stringify(locked)} disagrees with manifest version ${version}`,
      );
  const expectedSemver = (value, label) => {
    if (typeof value !== "string" || !strictSemver.test(value.trim()))
      throw new Error(
        `Version mismatch: ${label} ${JSON.stringify(value)} is not strict SemVer`,
      );
    if (value.trim() !== version)
      throw new Error(
        `Version mismatch: manifest version ${version} does not match ${label} ${value.trim()}`,
      );
  };
  for (const candidate of Array.isArray(expected) ? expected : [expected])
    if (typeof candidate === "string" && candidate.trim() !== "")
      expectedSemver(candidate, "expected version");
  if (
    typeof process.env.DSH_RELEASE_VERSION_NATIVE === "string" &&
    process.env.DSH_RELEASE_VERSION_NATIVE.trim() !== ""
  )
    expectedSemver(
      process.env.DSH_RELEASE_VERSION_NATIVE.trim(),
      "DSH_RELEASE_VERSION_NATIVE",
    );
  return version;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const project = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const version = checkVersions(
    project,
    process.env.DSH_EXPECTED_VERSION ?? process.argv[2],
  );
  console.log(`Version coherence check passed (${version})`);
}
