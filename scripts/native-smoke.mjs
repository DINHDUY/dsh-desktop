import { spawn } from "node:child_process";
import {
  access,
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, delimiter, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const project = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const podman = await executable("podman", "DSH_TEST_PODMAN");
const nativePlatform = `${process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux"}-${process.arch === "x64" ? "x86_64" : process.arch === "arm64" ? "aarch64" : "unsupported"}`;
let toolsArchive = process.env.DSH_TEST_TOOLS_ARCHIVE || "";
if (!toolsArchive) {
  const packaged = join(
    project,
    "resources/tools",
    `tools-${nativePlatform}.tar`,
  );
  try {
    await access(packaged);
    toolsArchive = packaged;
  } catch {
    /* A pre-provisioned test runner may use its supported installed helper. */
  }
}
const provider = toolsArchive
  ? ""
  : await executable("podman-compose", "DSH_TEST_PROVIDER");
const root = await mkdtemp(join(tmpdir(), "dsh-native-smoke-"));
const evidence = join(project, "test-results/native", basename(root));
async function executable(name, key) {
  if (process.env[key]) return process.env[key];
  for (const directory of (process.env.PATH || "").split(delimiter)) {
    const file = join(
      directory,
      process.platform === "win32" ? `${name}.exe` : name,
    );
    try {
      await access(file);
      return file;
    } catch {
      /* Search the next PATH directory. */
    }
  }
  throw new Error(`Required test executable is missing: ${name}`);
}
async function run(file, args, extra = {}, started) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(file, args, { cwd: project, ...extra });
    started?.(child);
    child.once("error", reject);
    child.once("exit", (code, signal) =>
      code === 0 && signal === null
        ? resolvePromise()
        : reject(new Error(`Native test process failed (${code ?? signal})`)),
    );
  });
}
async function runtime(args) {
  const connection = process.env.DSH_TEST_CONNECTION
    ? ["--connection", process.env.DSH_TEST_CONNECTION]
    : [];
  let output = "";
  await new Promise((resolvePromise, reject) => {
    const child = spawn(podman, [...connection, ...args], {
      stdio: ["ignore", "pipe", "ignore"],
    });
    child.stdout.on("data", (chunk) => {
      output += chunk;
    });
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error("Test resource cleanup failed")),
    );
  });
  return output;
}
let application;
let first;
try {
  if (!process.env.DSH_NATIVE_BINARY) {
    await run(
      "cargo",
      [
        "build",
        "--locked",
        "-p",
        "sandbox-desktop",
        "--features",
        "native-smoke",
      ],
      { stdio: "inherit" },
    );
  }
  const binary =
    process.env.DSH_NATIVE_BINARY ||
    join(
      project,
      "target/debug",
      process.platform === "win32" ? "sandbox-desktop.exe" : "sandbox-desktop",
    );
  const applicationOptions = {
    env: {
      ...process.env,
      DSH_NATIVE_SMOKE_ROOT: root,
      DSH_TEST_PODMAN: podman,
      DSH_TEST_PROVIDER: provider,
      DSH_TEST_TOOLS_ARCHIVE: toolsArchive,
    },
    stdio: ["ignore", "ignore", "inherit"],
    timeout: 240000,
  };
  first = run(binary, [], applicationOptions, (child) => {
    application = child;
  });
  // Attach rejection handling while observing first-instance initialization.
  let firstFailure;
  first.catch((error) => {
    firstFailure = error;
  });
  const deadline = performance.now() + 120000;
  while (performance.now() < deadline && !firstFailure) {
    try {
      await access(join(root, "data/settings.json"));
      break;
    } catch {
      /* The first instance has not persisted startup ownership yet. */
    }
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 50));
  }
  if (firstFailure) throw firstFailure;
  await run(binary, [], applicationOptions);
  await first;
  await mkdir(evidence, { recursive: true });
  try {
    await copyFile(join(root, "failure.json"), join(evidence, "failure.json"));
  } catch {
    /* No failure record is expected on success. */
  }
  const result = JSON.parse(await readFile(join(root, "ipc.json"), "utf8"));
  await copyFile(join(root, "ipc.json"), join(evidence, "ipc.json"));
  const navigation = JSON.parse(
    await readFile(join(root, "navigation.json"), "utf8"),
  );
  const second = JSON.parse(
    await readFile(join(root, "second-instance.json"), "utf8"),
  );
  const background = JSON.parse(
    await readFile(join(root, "background.json"), "utf8"),
  );
  const settings = JSON.parse(
    await readFile(join(root, "data/settings.json"), "utf8"),
  );
  const remaining = await runtime([
    "ps",
    "--all",
    "--filter",
    `label=io.deepseek.desktop.owner=${settings.owner}`,
    "--format",
    "{{.ID}}",
  ]).then((ids) => ids.trim());
  if (remaining)
    throw new Error("Default window close left owned containers behind");
  await writeFile(join(evidence, "close.json"), "true");
  await copyFile(
    join(root, "background.json"),
    join(evidence, "background.json"),
  );
  await copyFile(
    join(root, "navigation.json"),
    join(evidence, "navigation.json"),
  );
  await copyFile(
    join(root, "second-instance.json"),
    join(evidence, "second-instance.json"),
  );
  // Mirror of the denial list in src-tauri/src/smoke.rs.
  const deniedCommands = [
    "status",
    "start",
    "stop",
    "restart",
    "cancel",
    "check_updates",
    "set_background",
    "native_update",
    "set_network_policy",
    "get_network_policy",
    "take_logs",
    "get_data_mount",
    "set_data_mount",
  ];
  if (
    !background ||
    !navigation ||
    !second ||
    !result.bridge ||
    !result.rendered ||
    result.results.length !== deniedCommands.length ||
    result.results.some((r) => !r.denied) ||
    !deniedCommands.every((command) =>
      result.results.some((r) => r.command === command),
    )
  )
    throw new Error(
      "Actual Tauri remote WebView permission or rendering acceptance failed",
    );
  console.log(
    `Real Tauri WebView rendered the harness, denied ${deniedCommands.length} native commands and external navigation, focused the first instance, preserved the background session and stopped owned containers on normal close`,
  );
  console.log(`Native evidence: ${evidence}`);
} finally {
  if (
    application &&
    application.exitCode === null &&
    application.signalCode === null
  ) {
    application.kill("SIGKILL");
    try {
      await first;
    } catch {
      /* Failed test-owned applications are terminated before resource cleanup. */
    }
  }
  await mkdir(evidence, { recursive: true });
  try {
    await copyFile(join(root, "failure.json"), join(evidence, "failure.json"));
  } catch {
    /* No failure record is expected after a successful native scenario. */
  }
  let settings;
  try {
    settings = JSON.parse(
      await readFile(join(root, "data/settings.json"), "utf8"),
    );
  } catch {
    /* Startup may fail before allocating an owner. */
  }
  if (settings && /^[a-z0-9_-]+$/u.test(settings.owner)) {
    const rows = await runtime([
      "ps",
      "--all",
      "--filter",
      `label=io.deepseek.desktop.owner=${settings.owner}`,
      "--format",
      "{{.ID}} {{.Names}}",
    ]);
    // The guard owns the shared network namespace: Podman refuses to remove
    // it while a dependent container exists, so dependents go first.
    const ids = rows
      .trim()
      .split(/\s+/u)
      .filter(Boolean)
      .reduce(
        (ordered, row) => {
          const [id, ...names] = row.split(" ");
          if (names.join(" ").endsWith("-guard")) ordered[1].push(id);
          else ordered[0].push(id);
          return ordered;
        },
        [[], []],
      )
      .flat();
    for (const id of ids) await runtime(["rm", "--force", id]);
    for (const [kind, suffix] of [
      ["network", "net"],
      ["volume", "data"],
    ]) {
      try {
        await runtime([kind, "rm", `dsh-desktop-${settings.owner}-${suffix}`]);
      } catch {
        /* A rejected startup may not have created the resource. */
      }
    }
    for (const release of [
      settings.active,
      settings.previous,
      settings.ready,
    ].filter(Boolean)) {
      for (const [id, image] of Object.entries(release.images)) {
        try {
          await runtime([
            "untag",
            image.config_digest,
            `localhost/dsh-desktop-${settings.owner}/${id}:${release.version}`,
          ]);
        } catch {
          /* A failed import may not have assigned its release tag. */
        }
      }
    }
  }
  await rm(root, { recursive: true, force: true });
}
