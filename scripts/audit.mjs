import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const policy = JSON.parse(
  readFileSync(join(root, "audit-policy.json"), "utf8"),
).warnings;
const known = new Map(policy.map((entry) => [entry.id, entry]));
for (const entry of policy)
  if (
    !entry.id ||
    !entry.crate ||
    !entry.path ||
    !entry.platform ||
    !entry.rationale ||
    !entry.follow_up
  )
    throw new Error(
      "Every audit-policy entry needs id, crate, path, platform, rationale and follow_up",
    );

// 1. npm: full audit against the frozen lockfile; any advisory fails.
execFileSync("pnpm", ["audit", "--audit-level", "low"], {
  cwd: root,
  stdio: "inherit",
  // On Windows pnpm resolves to a .cmd shim, which execFile cannot start
  // without a shell.
  shell: process.platform === "win32",
});

// 2. Rust: cargo audit against Cargo.lock. Vulnerabilities always fail;
//    warnings fail unless covered by a reviewed policy entry. The policy is
//    one-directional: unused or stale entries also fail, forcing removal.
let report;
try {
  report = JSON.parse(
    execFileSync("cargo", ["audit", "--json"], {
      cwd: root,
      stdio: ["ignore", "pipe", "inherit"],
    }).toString(),
  );
} catch (error) {
  report = JSON.parse(error.stdout?.toString() ?? "{}");
}
if (report.vulnerabilities?.found)
  throw new Error(
    `cargo audit found ${report.vulnerabilities.found} vulnerabilities; known vulnerabilities cannot be excepted in audit-policy.json`,
  );
const used = new Set();
let unexpected = 0;
// cargo-audit groups warnings by kind (unmaintained, unsound, yanked, ...).
for (const item of Object.values(report.warnings ?? {}).flatMap(
  (v) => v ?? [],
)) {
  const id = item.advisory?.id;
  const entry = known.get(id);
  if (!entry || entry.crate !== item.package?.name || used.has(id)) {
    console.error(
      `Unreviewed cargo-audit warning ${id} for ${item.package?.name}@${item.package?.version}; add a reviewed audit-policy.json entry or fix the dependency`,
    );
    unexpected += 1;
    continue;
  }
  used.add(id);
  console.log(
    `Reviewed warning ${id} (${entry.crate}, ${entry.platform}): ${entry.follow_up}`,
  );
}
for (const id of known.keys())
  if (!used.has(id)) {
    console.error(
      `audit-policy.json entry ${id} no longer matches any cargo-audit warning; remove the stale entry`,
    );
    unexpected += 1;
  }

// 3. Yanked check: cargo audit's default run reports yanked resolutions as
//    warnings; their advisory ids never match a policy entry, so any yanked
//    dependency (direct or transitive) fails the gate above. Additionally the
//    manifest pins must resolve exactly, so a pin can never silently drift
//    to a different (possibly yanked) resolution.
for (const manifest of [
  join(root, "Cargo.toml"),
  join(root, "crates/controller/Cargo.toml"),
  join(root, "src-tauri/Cargo.toml"),
]) {
  const manifestText = readFileSync(manifest, "utf8");
  const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
  for (const match of manifestText.matchAll(
    /"([\w-]+)"\s*(?:=\s*)?\{?\s*version\s*=\s*"=(\d+\.\d+\.\d+[^",]*)"/gu,
  )) {
    const [, crate, pinned] = match;
    const lockMatch = lock.match(
      new RegExp(
        `name = "${crate}"\\nversion = "${pinned.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`,
      ),
    );
    if (!lockMatch)
      throw new Error(
        `Direct pin ${crate}=${pinned} does not resolve in Cargo.lock`,
      );
  }
}
if (unexpected > 0)
  throw new Error(`${unexpected} unreviewed audit findings; the gate failed`);
console.log(
  "Audit gate passed: no actionable advisories, policy entries current",
);
