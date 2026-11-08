import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const output = join(root, "resources/tools");
let work;
const suffix = process.platform === "win32" ? ".exe" : "";
const nativePlatform = `${process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux"}/${process.arch === "x64" ? "x86_64" : process.arch === "arm64" ? "aarch64" : "unsupported"}`;
async function run(file, args, capture = false, environment = {}) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(file, args, {
      cwd: root,
      env: {
        ...process.env,
        ...environment,
        ...(work
          ? { PYINSTALLER_CONFIG_DIR: join(work, "pyinstaller-cache") }
          : {}),
      },
      stdio: capture ? ["ignore", "pipe", "inherit"] : "inherit",
    });
    let text = "";
    if (capture)
      child.stdout.on("data", (bytes) => {
        text += bytes;
      });
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise(text)
        : reject(new Error("Standalone runtime preparation failed")),
    );
  });
}
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
async function source(packageName, version, directory) {
  const response = await fetch(
    `https://pypi.org/pypi/${packageName}/${version}/json`,
    { signal: AbortSignal.timeout(20000) },
  );
  if (!response.ok)
    throw new Error("Pinned helper source metadata is unavailable");
  const metadata = await response.json();
  const file = metadata.urls.find((item) => item.packagetype === "sdist");
  const lock = await readFile(
    join(root, "scripts/provider/requirements.txt"),
    "utf8",
  );
  if (!file || !lock.includes(`sha256:${file.digests.sha256}`))
    throw new Error("Helper source is not in the checksum lockfile");
  const download = await fetch(file.url, {
    signal: AbortSignal.timeout(60000),
  });
  if (!download.ok) throw new Error("Pinned helper source is unavailable");
  const bytes = Buffer.from(await download.arrayBuffer());
  if (hash(bytes) !== file.digests.sha256)
    throw new Error("Helper source checksum mismatch");
  await writeFile(join(directory, file.filename), bytes);
}
async function prepare() {
  if (!(await run("uv", ["--version"], true)).startsWith("uv 0.11.7 "))
    throw new Error("Runtime preparation requires uv 0.11.7");
  await mkdir(output, { recursive: true });
  work = await mkdtemp(join(output, "build-"));
  try {
    const environment = join(work, "python");
    await run("uv", [
      "venv",
      "--python",
      "3.13.12",
      "--no-python-downloads",
      environment,
    ]);
    const python = join(
      environment,
      process.platform === "win32" ? "Scripts/python.exe" : "bin/python",
    );
    await run("uv", [
      "pip",
      "sync",
      "--python",
      python,
      "--require-hashes",
      "scripts/provider/requirements.txt",
    ]);
    await run(python, [
      "-m",
      "PyInstaller",
      "--noconfirm",
      "--clean",
      "--onefile",
      "--name",
      "podman-compose",
      "--distpath",
      join(work, "dist"),
      "--workpath",
      join(work, "pyinstaller"),
      "--specpath",
      work,
      "scripts/provider/entrypoint.py",
    ]);
    const provider = join(work, "dist", `podman-compose${suffix}`);
    if (
      JSON.parse(
        await run(
          provider,
          ["--dry-run", "version", "--format", "json"],
          true,
          { PATH: work },
        ),
      ).version !== "1.6.0"
    )
      throw new Error("Standalone provider version mismatch");
    const bundle = join(work, "bundle");
    await rm(bundle, { recursive: true, force: true });
    await mkdir(join(bundle, "bin"), { recursive: true });
    await mkdir(join(bundle, "sources"), { recursive: true });
    await copyFile(provider, join(bundle, "bin", `podman-compose${suffix}`));
    await copyFile(
      join(root, "scripts/provider/entrypoint.py"),
      join(bundle, "sources/entrypoint.py"),
    );
    await copyFile(
      join(root, "scripts/provider/requirements.txt"),
      join(bundle, "sources/requirements.txt"),
    );
    for (const [name, version] of [
      ["podman-compose", "1.6.0"],
      ["PyInstaller", "6.22.3"],
      ["PyYAML", "6.0.3"],
      ["python-dotenv", "1.2.4"],
    ])
      await source(name, version, join(bundle, "sources"));
    const license = await fetch(
      "https://raw.githubusercontent.com/python/cpython/v3.13.12/LICENSE",
      { signal: AbortSignal.timeout(20000) },
    );
    if (!license.ok) throw new Error("Pinned Python license is unavailable");
    await writeFile(
      join(bundle, "sources/PYTHON-LICENSE"),
      await license.text(),
    );
    await writeFile(
      join(bundle, "NOTICE.txt"),
      "Standalone podman-compose 1.6.0 (GPL-2.0), Python 3.13.12 (PSF), PyInstaller 6.22.3 (GPL-2.0 with bootloader exception), PyYAML 6.0.3 (MIT), python-dotenv 1.2.4 (BSD-3-Clause). Corresponding helper sources, build entrypoint and checksum lockfile are in sources/. Python source: https://www.python.org/downloads/release/python-31312/. Build: Python 3.13.12, uv 0.11.7; uv pip sync --require-hashes sources/requirements.txt; python -m PyInstaller --onefile --name podman-compose sources/entrypoint.py.\n",
    );
    let podman = null;
    // Optional complete native runtime directory includes supporting binaries and their notices.
    if (process.env.DSH_PODMAN_BUNDLE_DIRECTORY) {
      const { cp } = await import("node:fs/promises");
      const directory = resolve(process.env.DSH_PODMAN_BUNDLE_DIRECTORY);
      await cp(directory, join(bundle, "podman"), {
        recursive: true,
        dereference: true,
      });
      podman = `podman/bin/podman${suffix}`;
      if (
        !(await run(join(bundle, podman), ["--version"], true)).startsWith(
          "podman version 6.1.",
        )
      )
        throw new Error(
          "Native Podman bundle must include version 6.1.x and supporting executables",
        );
      await stat(join(bundle, "podman/NOTICE.txt"));
    }
    const files = {};
    async function inventory(directory, prefix = "") {
      for (const entry of await readdir(directory, { withFileTypes: true })) {
        const name = `${prefix}${entry.name}`;
        const path = join(directory, entry.name);
        if (entry.isDirectory()) await inventory(path, `${name}/`);
        else if (entry.isFile()) {
          const info = await stat(path);
          files[name] = {
            bytes: info.size,
            sha256: hash(await readFile(path)),
            executable:
              name === `bin/podman-compose${suffix}` ||
              name.startsWith("podman/bin/") ||
              (info.mode & 0o111) !== 0,
          };
        } else
          throw new Error(
            "Runtime bundles may contain only regular files and directories",
          );
      }
    }
    await inventory(bundle);
    await writeFile(
      join(bundle, "bundle.json"),
      JSON.stringify({
        schema: 1,
        platform: nativePlatform,
        podman,
        provider: `bin/podman-compose${suffix}`,
        files,
      }),
    );
    const archive = join(
      output,
      `tools-${nativePlatform.replace("/", "-")}.tar`,
    );
    await run(python, [
      "-c",
      "import os,sys,tarfile; root,out=sys.argv[1:]; t=tarfile.open(out,'w'); [(t.add(os.path.join(p,f),arcname=os.path.relpath(os.path.join(p,f),root),recursive=False)) for p,_,fs in os.walk(root) for f in sorted(fs)]; t.close()",
      bundle,
      archive,
    ]);
    const sha256 = hash(await readFile(archive));
    await writeFile(`${archive}.sha256`, `${sha256}\n`);
    console.log(
      `Verified standalone runtime bundle: ${archive} (${(await stat(archive)).size} bytes)`,
    );
  } finally {
    await rm(work, { recursive: true, force: true });
  }
}
if (process.argv[2] !== "prepare") throw new Error("Use runtime.mjs prepare");
await prepare();
