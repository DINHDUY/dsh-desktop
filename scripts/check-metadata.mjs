import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

// Guard for security review SR-04: tracked files must not carry personal
// email addresses or absolute host-specific paths. Files under docs that
// quote security findings are allowlisted below.
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const allowlist = new Set(["docs/SECURITY-REVIEW-2026-12-18.md"]);
const rules = [
  {
    name: "personal email address",
    re: /[A-Za-z0-9._%+-]+@(?:live|gmail|yahoo|outlook|hotmail|icloud|me)\.[A-Za-z]{2,}/gu,
  },
  {
    // "/home/dshuser/…/" is the sandbox container user, not a host home directory.
    name: "absolute home-directory path",
    re: /\/(?:Users|home)\/(?!dshuser\/)[a-z0-9][a-z0-9._-]*\//gu,
  },
];
const files = execFileSync("git", ["ls-files"], {
  cwd: root,
  encoding: "utf8",
})
  .split("\n")
  .filter(Boolean)
  .filter((file) => !allowlist.has(file));
const failures = [];
for (const file of files) {
  const content = await readFile(join(root, file), "utf8").catch(() => null);
  if (content === null || content.includes("\0")) continue;
  for (const { name, re } of rules) {
    if (re.test(content)) failures.push(`${file}: ${name}`);
  }
}
if (failures.length > 0) {
  console.error(`Tracked-file metadata guard failed:\n${failures.join("\n")}`);
  process.exit(1);
}
console.log(`Metadata guard passed (${files.length} tracked files)`);
