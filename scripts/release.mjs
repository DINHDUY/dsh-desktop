import {
  createHash,
  createPrivateKey,
  createPublicKey,
  sign,
} from "node:crypto";
import { access, mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { validateDelivery } from "./runtime-delivery.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
function installerTargets() {
  return process.platform === "darwin"
    ? ["app", "dmg"]
    : process.platform === "win32"
      ? ["nsis"]
      : ["appimage"];
}
function required(env, key) {
  const value = env[key];
  if (!value) throw new Error(`Required release input is missing: ${key}`);
  return value;
}
function https(value) {
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password)
    throw new Error("Release metadata requires HTTPS");
  return value;
}
async function available(image, platform) {
  const [repository, digest] = image.registry
    .slice("ghcr.io/".length)
    .split("@");
  const tokenResponse = await fetch(
    `https://ghcr.io/token?scope=${encodeURIComponent(`repository:${repository}:pull`)}`,
    { signal: AbortSignal.timeout(20000) },
  );
  if (!tokenResponse.ok)
    throw new Error("Public GHCR access could not be verified");
  const token = await tokenResponse.json();
  const headers = {
    Authorization: `Bearer ${token.token ?? token.access_token}`,
    Accept:
      "application/vnd.oci.image.manifest.v1+json,application/vnd.docker.distribution.manifest.v2+json",
  };
  const response = await fetch(
    `https://ghcr.io/v2/${repository}/manifests/${digest}`,
    { headers, signal: AbortSignal.timeout(20000) },
  );
  if (!response.ok || response.headers.get("docker-content-digest") !== digest)
    throw new Error(
      "A referenced platform manifest is unavailable or has the wrong digest",
    );
  if (Number(response.headers.get("content-length")) > 1024 * 1024)
    throw new Error("Registry manifest exceeds its metadata size limit");
  const manifestBytes = Buffer.from(await response.arrayBuffer());
  if (
    `sha256:${createHash("sha256").update(manifestBytes).digest("hex")}` !==
    digest
  )
    throw new Error(
      "Published platform manifest bytes do not match their digest",
    );
  const manifest = JSON.parse(manifestBytes.toString("utf8"));
  if (manifest.config?.digest !== image.config_digest)
    throw new Error(
      "The published manifest does not match the signed image configuration",
    );
  const blob = await fetch(
    `https://ghcr.io/v2/${repository}/blobs/${image.config_digest}`,
    { headers, signal: AbortSignal.timeout(20000) },
  );
  if (!blob.ok)
    throw new Error("The published image configuration is unavailable");
  if (Number(blob.headers.get("content-length")) > 1024 * 1024)
    throw new Error("Registry configuration exceeds its metadata size limit");
  const configBytes = Buffer.from(await blob.arrayBuffer());
  if (
    `sha256:${createHash("sha256").update(configBytes).digest("hex")}` !==
    image.config_digest
  )
    throw new Error("Published configuration bytes do not match their digest");
  const config = JSON.parse(configBytes.toString("utf8"));
  if (`${config.os}/${config.architecture}` !== platform)
    throw new Error("The published image has the wrong architecture");
}
async function readReleaseManifest(projectRoot) {
  return JSON.parse(
    await readFile(
      join(projectRoot, "resources/releases/manifest.json"),
      "utf8",
    ),
  );
}
async function pathExists(path) {
  try {
    await access(path);
    return true;
  } catch {
    return false;
  }
}
// Release bundle resources: only this release's verified files, minus the
// whole-directory base mapping. Development images (other versions under
// releases/) and the compose provider tar under tools/ are never bundled for
// a signed release. See the RFC 7396 merge note in configure().
export { bundledResources };
async function bundledResources(release, resourcesDir) {
  const entries = {
    "source-compose.yml": "resources/source-compose.yml",
    "updates.json": "resources/updates.json",
    "runtime.json": "resources/runtime.json",
    notices: "resources/notices",
    "releases/manifest.json": "resources/releases/manifest.json",
    [`releases/${release.version}`]: `resources/releases/${release.version}`,
  };
  const resources = { "../resources/": null };
  for (const [source, target] of Object.entries(entries)) {
    if (!(await pathExists(join(resourcesDir, source))))
      throw new Error(`Release bundle requires resources/${source}`);
    resources[`../resources/${source}`] = target;
  }
  return resources;
}
async function configure(env = process.env, projectRoot = root) {
  const release = await readReleaseManifest(projectRoot);
  const nativePlatform =
    process.arch === "arm64"
      ? "linux/arm64"
      : process.arch === "x64"
        ? "linux/amd64"
        : "unsupported";
  if (release.platform !== nativePlatform)
    throw new Error(
      "Installers require runtime resources prepared for the native architecture",
    );
  if (env.DSH_DEVELOPMENT === "1") {
    if (
      Object.values(release.images).some(
        (image) => !/^localhost\/.+@sha256:[0-9a-f]{64}$/u.test(image.registry),
      )
    )
      throw new Error(
        "Development installers require local development images; unset DSH_DEVELOPMENT for GHCR release installers",
      );
    const config = {
      bundle: { createUpdaterArtifacts: false, targets: installerTargets() },
    };
    if (process.platform === "darwin" && env.APPLE_SIGNING_IDENTITY)
      config.bundle.macOS = { signingIdentity: env.APPLE_SIGNING_IDENTITY };
    if (process.platform === "win32" && env.DSH_WINDOWS_SIGN_COMMAND)
      config.bundle.windows = { signCommand: env.DSH_WINDOWS_SIGN_COMMAND };
    await writeFile(
      join(projectRoot, "src-tauri/tauri.release.conf.json"),
      `${JSON.stringify(config, null, 2)}\n`,
    );
    console.log(
      "Development installer configuration written; release signing and update-channel gates are skipped (DSH_DEVELOPMENT=1)",
    );
    return;
  }
  required(env, "DSH_GITHUB_OWNER");
  required(env, "DSH_GITHUB_REPOSITORY");
  if (
    Object.values(release.images).some(
      (image) => !/^ghcr\.io\/.+@sha256:[0-9a-f]{64}$/u.test(image.registry),
    )
  )
    throw new Error(
      "Signed installers require matching native-architecture immutable GHCR images",
    );
  const updates = {
    endpoint: https(required(env, "DSH_CONTAINER_UPDATE_URL")),
    public_key: required(env, "DSH_CONTAINER_PUBLIC_KEY"),
  };
  if (Buffer.from(updates.public_key, "base64").length !== 32)
    throw new Error(
      "Container public key must be a base64 Ed25519 raw public key",
    );
  const runtime = JSON.parse(
    await readFile(required(env, "DSH_RUNTIME_MANIFEST_FILE"), "utf8"),
  );
  validateDelivery(runtime, process.platform);
  const config = {
    bundle: {
      targets: installerTargets(),
      // The base config bundles every directory under resources/, which for a
      // signed release pulls in stale development images and the compose
      // provider tar. Apple's notarization service deserializes nested
      // archives and rejects unsigned Mach-O files found inside them
      // (PyInstaller binaries and other platform prebuilds), so the release
      // bundle replaces the whole-directory mapping with just this release's
      // verified files. Merged as RFC 7396 JSON patch: null removes the base
      // mapping.
      resources: await bundledResources(
        release,
        join(projectRoot, "resources"),
      ),
    },
    plugins: {
      updater: {
        pubkey: required(env, "DSH_NATIVE_PUBLIC_KEY"),
        requireSignedVersion: true,
        endpoints: [https(required(env, "DSH_NATIVE_UPDATE_URL"))],
      },
    },
  };
  if (process.platform === "darwin") {
    required(env, "APPLE_SIGNING_IDENTITY");
    required(env, "APPLE_ID");
    required(env, "APPLE_PASSWORD");
    required(env, "APPLE_TEAM_ID");
  }
  if (process.platform === "win32") {
    if (env.DSH_WINDOWS_SIGN_COMMAND)
      config.bundle.windows = { signCommand: env.DSH_WINDOWS_SIGN_COMMAND };
    else
      console.log(
        "DSH_WINDOWS_SIGN_COMMAND is unset: the Windows installer will publish unsigned (SmartScreen warning) until Authenticode signing is configured",
      );
  }
  required(env, "TAURI_SIGNING_PRIVATE_KEY");
  await writeFile(
    join(projectRoot, "resources/updates.json"),
    `${JSON.stringify(updates, null, 2)}\n`,
  );
  await writeFile(
    join(projectRoot, "resources/runtime.json"),
    `${JSON.stringify(runtime, null, 2)}\n`,
  );
  await writeFile(
    join(projectRoot, "src-tauri/tauri.release.conf.json"),
    `${JSON.stringify(config, null, 2)}\n`,
  );
  console.log(
    "Release runtime, update channels and signing prerequisites configured",
  );
}

export { configure };

async function metadata() {
  const files = process.argv.slice(3);
  if (files.length === 0)
    throw new Error(
      "Provide each architecture's manifest.json after every image artifact is published",
    );
  const releases = await Promise.all(
    files.map(async (file) => JSON.parse(await readFile(file, "utf8"))),
  );
  const sequence = releases[0].sequence;
  if (
    releases.length !== 2 ||
    JSON.stringify(releases.map((r) => r.platform).sort()) !==
      JSON.stringify(["linux/amd64", "linux/arm64"]) ||
    releases.some(
      (r) =>
        r.schema !== 1 ||
        r.sequence !== sequence ||
        r.version !== releases[0].version ||
        r.desktop !== releases[0].desktop ||
        r.compose_sha256 !== releases[0].compose_sha256 ||
        r.compose_sha256 !==
          createHash("sha256").update(r.compose).digest("hex"),
    )
  )
    throw new Error("Both architecture releases must form one sequence");
  for (const release of releases)
    for (const image of Object.values(release.images))
      if (!/^ghcr\.io\/.+@sha256:[0-9a-f]{64}$/u.test(image.registry))
        throw new Error("Cannot sign a development image release");
  await Promise.all(
    releases.flatMap((release) =>
      Object.values(release.images).map((image) =>
        available(image, release.platform),
      ),
    ),
  );
  const key = createPrivateKey(
    await readFile(required(process.env, "DSH_CONTAINER_SIGNING_KEY_FILE")),
  );
  if (key.asymmetricKeyType !== "ed25519")
    throw new Error("Container metadata requires an Ed25519 signing key");
  const publicKey = createPublicKey(key)
    .export({ format: "der", type: "spki" })
    .subarray(-32)
    .toString("base64");
  if (publicKey !== required(process.env, "DSH_CONTAINER_PUBLIC_KEY"))
    throw new Error("The signing key does not match the embedded public key");
  const payload = Buffer.from(
    JSON.stringify({ schema: 1, sequence, releases }),
  );
  const envelope = {
    payload: payload.toString("base64"),
    signature: sign(null, payload, key).toString("base64"),
  };
  await mkdir(join(root, "dist"), { recursive: true });
  await writeFile(
    join(root, "dist/container-channel.json"),
    `${JSON.stringify(envelope)}\n`,
  );
  console.log(
    "Signed coherent container metadata; publish only after artifact availability checks",
  );
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv[2] === "configure") await configure();
  else if (process.argv[2] === "metadata") await metadata();
  else throw new Error("Use release.mjs configure|metadata");
}
