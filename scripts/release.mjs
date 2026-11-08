import {
  createHash,
  createPrivateKey,
  createPublicKey,
  sign,
} from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { validateDelivery } from "./runtime-delivery.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
function required(key) {
  const value = process.env[key];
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
async function configure() {
  required("DSH_GITHUB_OWNER");
  required("DSH_GITHUB_REPOSITORY");
  const release = JSON.parse(
    await readFile(join(root, "resources/releases/manifest.json"), "utf8"),
  );
  const nativePlatform =
    process.arch === "arm64"
      ? "linux/arm64"
      : process.arch === "x64"
        ? "linux/amd64"
        : "unsupported";
  if (
    release.platform !== nativePlatform ||
    Object.values(release.images).some(
      (image) => !/^ghcr\.io\/.+@sha256:[0-9a-f]{64}$/u.test(image.registry),
    )
  )
    throw new Error(
      "Signed installers require matching native-architecture immutable GHCR images",
    );
  const updates = {
    endpoint: https(required("DSH_CONTAINER_UPDATE_URL")),
    public_key: required("DSH_CONTAINER_PUBLIC_KEY"),
  };
  if (Buffer.from(updates.public_key, "base64").length !== 32)
    throw new Error(
      "Container public key must be a base64 Ed25519 raw public key",
    );
  const runtime = JSON.parse(
    await readFile(required("DSH_RUNTIME_MANIFEST_FILE"), "utf8"),
  );
  validateDelivery(runtime, process.platform);
  const config = {
    bundle: {
      targets:
        process.platform === "darwin"
          ? ["app", "dmg"]
          : process.platform === "win32"
            ? ["nsis"]
            : ["appimage"],
    },
    plugins: {
      updater: {
        pubkey: required("DSH_NATIVE_PUBLIC_KEY"),
        requireSignedVersion: true,
        endpoints: [https(required("DSH_NATIVE_UPDATE_URL"))],
      },
    },
  };
  if (process.platform === "darwin") {
    required("APPLE_SIGNING_IDENTITY");
    required("APPLE_ID");
    required("APPLE_PASSWORD");
    required("APPLE_TEAM_ID");
  }
  if (process.platform === "win32")
    config.bundle.windows = {
      signCommand: required("DSH_WINDOWS_SIGN_COMMAND"),
    };
  required("TAURI_SIGNING_PRIVATE_KEY");
  await writeFile(
    join(root, "resources/updates.json"),
    `${JSON.stringify(updates, null, 2)}\n`,
  );
  await writeFile(
    join(root, "resources/runtime.json"),
    `${JSON.stringify(runtime, null, 2)}\n`,
  );
  await writeFile(
    join(root, "src-tauri/tauri.release.conf.json"),
    `${JSON.stringify(config, null, 2)}\n`,
  );
  console.log(
    "Release runtime, update channels and signing prerequisites configured",
  );
}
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
    await readFile(required("DSH_CONTAINER_SIGNING_KEY_FILE")),
  );
  if (key.asymmetricKeyType !== "ed25519")
    throw new Error("Container metadata requires an Ed25519 signing key");
  const publicKey = createPublicKey(key)
    .export({ format: "der", type: "spki" })
    .subarray(-32)
    .toString("base64");
  if (publicKey !== required("DSH_CONTAINER_PUBLIC_KEY"))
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
if (process.argv[2] === "configure") await configure();
else if (process.argv[2] === "metadata") await metadata();
else throw new Error("Use release.mjs configure|metadata");
