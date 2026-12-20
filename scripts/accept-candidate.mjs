import { spawn } from "node:child_process";
import { chmod, mkdtemp, readdir, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { recordIdentity } from "./native-release.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const extension = (target) =>
  target.startsWith("darwin")
    ? ".app.tar.gz"
    : target.startsWith("windows")
      ? ".exe"
      : ".AppImage";

function execute(file, args, options) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(file, args, { stdio: "inherit", ...options });
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error(`Candidate preparation failed: ${file}`)),
    );
  });
}

/** Verify the candidate belongs to this release identity and locate an executable form. */
export async function acceptCandidate(
  directory,
  target,
  { descriptorSha256, commit, platform = process.platform },
) {
  if (
    ![
      "darwin-aarch64",
      "darwin-x86_64",
      "windows-x86_64",
      "linux-x86_64",
      "linux-aarch64",
    ].includes(target)
  )
    throw new Error("Unsupported native release target");
  const native = target.startsWith("darwin")
    ? "darwin"
    : target.startsWith("windows")
      ? "win32"
      : "linux";
  if (platform !== native)
    throw new Error(
      `Candidate ${target} can only be exercised on its native platform`,
    );
  const version = JSON.parse(
    await readFile(join(root, "package.json"), "utf8"),
  ).version;
  const [record] = await recordIdentity(
    directory,
    { descriptorSha256, commit, version },
    [target],
  );
  const updater = record.files.find((entry) => entry.kind === "updater");
  if (!updater)
    throw new Error(`Candidate record has no updater artifact: ${target}`);
  if (!updater.file.endsWith(extension(target)))
    throw new Error(`Updater artifact has the wrong extension: ${target}`);
  const source = join(directory, updater.file);
  // A Windows candidate is directly executable; macOS and Linux candidates are
  // unpacked so acceptance exercises the shipped bundle and its resources.
  if (native === "win32") return { binary: source, workspace: null };
  const workspace = await mkdtemp(join(tmpdir(), "dsh-candidate-"));
  if (native === "darwin") {
    await execute("tar", ["-xzf", source, "-C", workspace]);
    const app = (await readdir(workspace)).find((entry) =>
      entry.endsWith(".app"),
    );
    const contents = join(workspace, app, "Contents/MacOS");
    const entries = await readdir(contents);
    if (entries.length !== 1)
      throw new Error("Candidate application exposes no single executable");
    return { binary: join(contents, entries[0]), workspace };
  }
  await chmod(source, 0o755);
  await execute(source, ["--appimage-extract"], { cwd: workspace });
  const binDir = join(workspace, "squashfs-root", "usr", "bin");
  const entries = await readdir(binDir);
  if (entries.length !== 1)
    throw new Error("Candidate AppImage does not expose exactly one binary");
  return { binary: join(binDir, entries[0]), workspace };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const target = args.find((arg) => !arg.startsWith("--"));
  const directory = resolve(
    args.find((arg) => arg.startsWith("--directory="))?.slice(12) ??
      join(root, "release-native"),
  );
  const result = await acceptCandidate(directory, target, {
    descriptorSha256: process.env.DSH_DESCRIPTOR_SHA256,
    commit: process.env.DSH_DESKTOP_COMMIT,
  });
  if (process.env.GITHUB_OUTPUT)
    await writeFile(
      process.env.GITHUB_OUTPUT,
      `candidate_binary=${result.binary}\n` +
        (result.workspace ? `candidate_workspace=${result.workspace}\n` : ""),
    );
  console.log(
    `Candidate ${target} verified against the release identity; executable at ${result.binary}`,
  );
}
