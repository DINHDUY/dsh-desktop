import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { validateDelivery } from "./runtime-delivery.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

// One immutable descriptor validates every release input exactly once, before any
// image build, signing or publication starts. Downstream jobs consume the serialized
// descriptor's SHA-256 and fail on any conflicting input instead of rereading mutable
// workflow variables. The descriptor carries no credential, private key, bearer URL
// or test launch token: only public identities, public verification keys and
// public HTTPS endpoints.
const targets = {
  "darwin-aarch64": "MACOS_ARM64",
  "darwin-x86_64": "MACOS_AMD64",
  "windows-x86_64": "WINDOWS_AMD64",
  "linux-x86_64": "LINUX_AMD64",
  "linux-aarch64": "LINUX_ARM64",
};
const deliveryPlatform = { MACOS: "darwin", WINDOWS: "win32", LINUX: "linux" };

/** Active native installers. Unset means every target; a list temporarily suspends the rest. */
export function selectedTargets(env = process.env) {
  const raw = env.DSH_NATIVE_TARGETS?.trim();
  if (!raw) return Object.keys(targets);
  const requested = raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  if (
    requested.length === 0 ||
    new Set(requested).size !== requested.length ||
    requested.some((target) => !targets[target])
  )
    throw new Error(
      "DSH_NATIVE_TARGETS must list each supported native target once",
    );
  return Object.keys(targets).filter((target) => requested.includes(target));
}

function required(env, key) {
  const value = env[key]?.trim();
  if (!value) throw new Error(`Required release input is missing: ${key}`);
  return value;
}
function https(value) {
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password)
    throw new Error("Release endpoints must be credential-free HTTPS URLs");
  return value;
}
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** Deterministic serialization: key order and indentation are part of the identity. */
export function serialize(descriptor) {
  return `${JSON.stringify(descriptor, null, 2)}\n`;
}

export async function prepare(env = process.env, projectRoot = root) {
  const commit = required(env, "DSH_DESKTOP_COMMIT");
  if (!/^[0-9a-f]{40}$/u.test(commit))
    throw new Error("DSH_DESKTOP_COMMIT must be a full 40-character SHA");
  const nativeVersion = required(env, "DSH_NATIVE_VERSION");
  if (!/^\d+\.\d+\.\d+$/u.test(nativeVersion))
    throw new Error("DSH_NATIVE_VERSION must be strict SemVer");
  const nativeManifest = JSON.parse(
    await readFile(join(projectRoot, "package.json"), "utf8"),
  );
  if (nativeManifest.version !== nativeVersion)
    throw new Error(
      `DSH_NATIVE_VERSION ${nativeVersion} does not match package.json ${nativeManifest.version}`,
    );
  const containerVersion = required(env, "DSH_CONTAINER_VERSION");
  if (!/^[a-z0-9][a-z0-9_-]{0,79}$/u.test(containerVersion))
    throw new Error(
      "DSH_CONTAINER_VERSION must be the filesystem-safe container release identifier",
    );
  const sequence = Number(required(env, "DSH_RELEASE_SEQUENCE"));
  if (!Number.isSafeInteger(sequence) || sequence < 1)
    throw new Error("DSH_RELEASE_SEQUENCE must be a positive integer");
  const sandboxRepository = required(env, "DSH_SANDBOX_REPOSITORY");
  if (!/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/u.test(sandboxRepository))
    throw new Error("DSH_SANDBOX_REPOSITORY must be an owner/name pair");
  const sandboxRevision = required(env, "DSH_SANDBOX_REVISION");
  if (!/^[0-9a-f]{40}$/u.test(sandboxRevision))
    throw new Error("DSH_SANDBOX_REVISION must be a full 40-character SHA");
  const owner = required(env, "DSH_GITHUB_OWNER");
  const repository = required(env, "DSH_GITHUB_REPOSITORY");
  if (
    !/^[a-zA-Z0-9_.-]+$/u.test(owner) ||
    !/^[a-zA-Z0-9_.-]+$/u.test(repository)
  )
    throw new Error("DSH_GITHUB_OWNER and DSH_GITHUB_REPOSITORY are invalid");
  const imageName = required(env, "DSH_IMAGE_NAME");
  if (!/^[a-z0-9][a-z0-9_-]{0,79}$/u.test(imageName))
    throw new Error("DSH_IMAGE_NAME must be a lowercase registry name");

  const nativeKey = required(env, "DSH_NATIVE_PUBLIC_KEY");
  const nativeKeyLines = Buffer.from(nativeKey, "base64")
    .toString("utf8")
    .trim()
    .split(/\r?\n/u);
  const nativeKeyBytes = Buffer.from(nativeKeyLines[1] || "", "base64");
  if (
    !nativeKeyLines[0]?.startsWith("untrusted comment:") ||
    nativeKeyBytes.length !== 42 ||
    nativeKeyBytes.subarray(0, 2).toString() !== "Ed"
  )
    throw new Error("DSH_NATIVE_PUBLIC_KEY must be a base64 Tauri public key");
  const containerKey = required(env, "DSH_CONTAINER_PUBLIC_KEY");
  if (Buffer.from(containerKey, "base64").length !== 32)
    throw new Error(
      "DSH_CONTAINER_PUBLIC_KEY must be a base64 Ed25519 raw public key",
    );
  const verificationKeys = {
    DSH_NATIVE_PUBLIC_KEY: nativeKey,
    DSH_CONTAINER_PUBLIC_KEY: containerKey,
  };

  // The compose source is only trustworthy when its pin came from the clean
  // checkout in Section 1; a mismatch is refused before any image starts.
  const composeBytes = await readFile(
    isAbsolute(required(env, "DSH_SANDBOX_COMPOSE"))
      ? required(env, "DSH_SANDBOX_COMPOSE")
      : join(projectRoot, required(env, "DSH_SANDBOX_COMPOSE")),
    "utf8",
  );
  const composeSha = digest(Buffer.from(composeBytes));
  const pinnedCompose = env.DSH_SANDBOX_COMPOSE_SHA256?.trim();
  if (pinnedCompose && pinnedCompose !== composeSha)
    throw new Error(
      "The checked-out sandbox compose does not match the pinned checksum",
    );

  const active = selectedTargets(env);
  const suspended = Object.keys(targets).filter(
    (target) => !active.includes(target),
  );
  // A partial dispatch is an explicit suspension, not missing evidence. It must
  // not replace the coordinated update channels. A complete release still fails
  // closed when acceptance is skipped.
  if (env.DSH_REQUIRE_ACCEPTANCE === "false" && suspended.length === 0)
    throw new Error("A complete five-target release cannot skip acceptance");
  const runtimeManifests = {};
  for (const target of active) {
    const key = targets[target];
    const manifest = JSON.parse(required(env, `DSH_RUNTIME_${key}`));
    const family = key.split("_")[0];
    validateDelivery(manifest, deliveryPlatform[family]);
    const bytes = Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`);
    runtimeManifests[target] = { sha256: digest(bytes), manifest };
  }

  const runId = Number(env.DSH_WORKFLOW_RUN_ID);
  const descriptor = {
    schema: 1,
    publish: env.DSH_PUBLISH === "true",
    desktop: {
      repository: `${owner}/${repository}`,
      commit,
      version: nativeVersion,
    },
    container: { version: containerVersion, sequence },
    sandbox: {
      repository: sandboxRepository,
      revision: sandboxRevision,
      compose_sha256: composeSha,
    },
    registry: {
      owner,
      image_name: imageName,
      guard_image_name: `${imageName}-guard`,
    },
    endpoints: {
      native_update_url: https(required(env, "DSH_NATIVE_UPDATE_URL")),
      container_update_url: https(required(env, "DSH_CONTAINER_UPDATE_URL")),
    },
    verification_keys: verificationKeys,
    runtime_manifests: runtimeManifests,
    native_targets: active,
    ...(suspended.length > 0 ? { suspended_targets: suspended } : {}),
    update_channels: suspended.length === 0,
    image_platforms: ["linux/amd64", "linux/arm64"],
    ...(Number.isSafeInteger(runId) && runId > 0
      ? { workflow_run_id: runId }
      : {}),
  };
  const bytes = Buffer.from(serialize(descriptor));
  const identity = digest(bytes);
  await mkdir(join(projectRoot, "dist"), { recursive: true });
  await writeFile(join(projectRoot, "dist/release-descriptor.json"), bytes);
  return { descriptor, identity, bytes };
}

export async function verify(env = process.env, projectRoot = root) {
  const bytes = await readFile(
    join(projectRoot, "dist/release-descriptor.json"),
  );
  const identity = digest(bytes);
  const declared = env.DSH_DESCRIPTOR_SHA256?.trim();
  if (declared && declared !== identity)
    throw new Error("The release descriptor bytes do not match its SHA-256");
  const descriptor = JSON.parse(bytes.toString("utf8"));
  if (descriptor.schema !== 1)
    throw new Error("Unsupported release descriptor schema");
  if (!Array.isArray(descriptor.native_targets))
    throw new Error("The release descriptor is structurally incomplete");
  return { descriptor, identity, bytes };
}

/** Extract one target's validated runtime manifest for its consuming job. */
export async function runtimeFor(
  target,
  env = process.env,
  projectRoot = root,
) {
  const { descriptor } = await verify(env, projectRoot);
  const manifest = descriptor.runtime_manifests?.[target];
  if (!manifest)
    throw new Error(
      `The release descriptor has no runtime manifest: ${target}`,
    );
  await mkdir(join(projectRoot, "dist"), { recursive: true });
  const file = join(projectRoot, `dist/runtime-${target}.json`);
  await writeFile(
    file,
    Buffer.from(`${JSON.stringify(manifest.manifest, null, 2)}\n`),
  );
  return file;
}

/** Re-verify this job's checked-out compose against the descriptor's pin. */
export async function composeCheck(
  file,
  env = process.env,
  projectRoot = root,
) {
  const { descriptor } = await verify(env, projectRoot);
  const bytes = await readFile(
    isAbsolute(file) ? file : join(projectRoot, file),
  );
  const sha = digest(bytes);
  if (sha !== descriptor.sandbox.compose_sha256)
    throw new Error(
      "The checked-out sandbox compose does not match the descriptor",
    );
  if (
    (env.DSH_SANDBOX_REPOSITORY &&
      env.DSH_SANDBOX_REPOSITORY !== descriptor.sandbox.repository) ||
    (env.DSH_SANDBOX_REVISION &&
      env.DSH_SANDBOX_REVISION !== descriptor.sandbox.revision)
  )
    throw new Error(
      "The checked-out sandbox source conflicts with the descriptor",
    );
  return sha;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const operation = process.argv[2];
  const output = [];
  let summary;
  if (operation === "prepare") {
    const result = await prepare();
    output.push(`descriptor_sha256=${result.identity}`);
    output.push(`publish=${result.descriptor.publish}`);
    output.push(
      `native_targets=${JSON.stringify(result.descriptor.native_targets)}`,
    );
    output.push(`update_channels=${result.descriptor.update_channels}`);
    summary = `Release descriptor prepared (${result.identity})`;
  } else if (operation === "verify") {
    const result = await verify();
    output.push(`descriptor_sha256=${result.identity}`);
    summary = `Release descriptor verified (${result.identity})`;
  } else if (operation === "runtime") {
    const file = await runtimeFor(process.argv[3]);
    output.push(`DSH_RUNTIME_MANIFEST_FILE=${file}`);
    summary = `Runtime manifest extracted for ${process.argv[3]}`;
  } else if (operation === "compose-check") {
    summary = `Sandbox compose matches the descriptor (${await composeCheck(process.argv[3])})`;
  } else {
    throw new Error(
      "Use release-descriptor.mjs prepare|verify|runtime|compose-check",
    );
  }
  if (process.env.GITHUB_OUTPUT)
    await writeFile(process.env.GITHUB_OUTPUT, `${output.join("\n")}\n`);
  console.log(summary);
}
