import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdir, readFile, rename, stat, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import YAML from "yaml";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const destination = join(root, "resources/releases");
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");
const identifier = (text) => /^[a-z0-9][a-z0-9_-]{0,79}$/u.test(text);
/** Compatibility range for the desktop app that consumes this manifest. */
async function desktopCompatibility() {
  const { version } = JSON.parse(
    await readFile(join(root, "package.json"), "utf8"),
  );
  const match = /^(\d+)\.(\d+)\.(\d+)$/u.exec(version);
  if (!match)
    throw new Error(
      `Unsupported desktop version for release metadata: ${version}`,
    );
  return `>=${version}, <${match[1]}.${Number(match[2]) + 1}.0`;
}
/** Execute Podman with a selected connection; never print container startup logs. */
async function podman(args) {
  const global = process.env.DSH_PODMAN_CONNECTION
    ? ["--connection", process.env.DSH_PODMAN_CONNECTION]
    : [];
  return new Promise((resolvePromise, reject) => {
    const child = spawn(
      process.env.DSH_TEST_PODMAN || "podman",
      [...global, ...args],
      {
        cwd: root,
        stdio: ["ignore", "pipe", "inherit"],
      },
    );
    let output = "";
    child.stdout.setEncoding("utf8").on("data", (chunk) => {
      output += chunk;
    });
    child.on("error", reject);
    child.on("exit", (code, signal) =>
      code === 0 && signal === null
        ? resolvePromise(output)
        : reject(new Error(`Podman ${args[0]} failed (${code ?? signal})`)),
    );
  });
}
async function checksum(file) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
}
async function verify() {
  const manifest = JSON.parse(
    await readFile(join(destination, "manifest.json"), "utf8"),
  );
  if (
    manifest.schema !== 1 ||
    !identifier(manifest.version) ||
    manifest.compose_sha256 !== digest(manifest.compose) ||
    !["linux/arm64", "linux/amd64"].includes(manifest.platform)
  )
    throw new Error("Invalid packaged release identity");
  if (
    process.env.DSH_IMAGE_PLATFORM &&
    manifest.platform !== process.env.DSH_IMAGE_PLATFORM
  )
    throw new Error("Installer/archive architecture mismatch");
  const compose = YAML.parse(manifest.compose);
  if (
    JSON.stringify(Object.keys(compose.services).sort()) !==
    JSON.stringify(Object.keys(manifest.services).sort())
  )
    throw new Error("Missing service image mapping");
  const required = [...new Set(Object.values(manifest.services))].sort();
  if (
    JSON.stringify(required) !==
    JSON.stringify(Object.keys(manifest.images).sort())
  )
    throw new Error("Missing or unnecessary runtime archives");
  for (const [id, image] of Object.entries(manifest.images)) {
    if (
      !identifier(id) ||
      image.archive !== `${id}.tar` ||
      !/^sha256:[0-9a-f]{64}$/u.test(image.config_digest) ||
      !/@sha256:[0-9a-f]{64}$/u.test(image.registry)
    )
      throw new Error("Invalid immutable runtime identity");
    const file = join(destination, manifest.version, image.archive);
    if (
      (await stat(file)).size !== image.bytes ||
      (await checksum(file)) !== image.sha256
    )
      throw new Error(`Archive verification failed: ${id}`);
  }
  console.log(
    `Verified ${required.length} runtime archives for ${manifest.platform} (${manifest.version})`,
  );
  return manifest;
}
async function prepare() {
  const source = resolve(
    root,
    process.env.DSH_COMPOSE_SOURCE || "../deepseek-sandbox/podman-compose.yml",
  );
  const composeText = await readFile(source, "utf8").catch(() => {
    throw new Error(`Missing sandbox compose source: ${source}`);
  });
  const compose = YAML.parse(composeText);
  const development = process.env.DSH_DEVELOPMENT === "1";
  const version =
    process.env.DSH_CONTAINER_VERSION || (development ? "development" : "");
  const sequence = Number(
    process.env.DSH_RELEASE_SEQUENCE || (development ? "1" : "0"),
  );
  const platform = process.env.DSH_IMAGE_PLATFORM;
  if (
    !identifier(version) ||
    !Number.isSafeInteger(sequence) ||
    sequence < 1 ||
    !["linux/arm64", "linux/amd64"].includes(platform)
  )
    throw new Error(
      "Set a release version, positive sequence and Linux image platform",
    );
  const images = {};
  const services = {};
  const seen = new Map();
  await mkdir(join(destination, version), { recursive: true });
  for (const [name, service] of Object.entries(compose.services)) {
    if (!identifier(name) || typeof service.image !== "string")
      throw new Error("Every service/profile requires a runtime image");
    // All profiles are bundled. Build instructions remain only in the source used by CI.
    // The namespace guard has its own image and release reference; the
    // harness keeps the published product-image reference.
    const developmentReference =
      name === "guard"
        ? process.env.DSH_DEVELOPMENT_GUARD_IMAGE || service.image
        : process.env.DSH_DEVELOPMENT_IMAGE || service.image;
    const publishedReference =
      name === "guard"
        ? process.env.DSH_GUARD_IMAGE_REPOSITORY
        : process.env.DSH_IMAGE_REPOSITORY;
    const reference = development ? developmentReference : publishedReference;
    if (
      !reference ||
      (!development && !/^ghcr\.io\/.+@sha256:[0-9a-f]{64}$/u.test(reference))
    )
      throw new Error(
        "Published runtime services require immutable GHCR platform references",
      );
    const info = JSON.parse(await podman(["image", "inspect", reference]))[0];
    if (`${info.Os}/${info.Architecture}` !== platform)
      throw new Error(`Wrong architecture for ${name}`);
    const configDigest = `sha256:${info.Id.replace(/^sha256:/u, "")}`;
    const registry = development
      ? `${service.image.split(":")[0]}@${info.Digest}`
      : reference;
    if (seen.has(configDigest)) {
      services[name] = seen.get(configDigest);
      continue;
    }
    const id = `image-${configDigest.slice(7, 23)}`;
    seen.set(configDigest, id);
    services[name] = id;
    const file = join(destination, version, `${id}.tar`);
    const temporary = `${file}.partial`;
    await podman([
      "save",
      "--format",
      "oci-archive",
      "--output",
      temporary,
      configDigest,
    ]);
    await rename(temporary, file);
    images[id] = {
      registry,
      config_digest: configDigest,
      archive: `${id}.tar`,
      bytes: (await stat(file)).size,
      sha256: await checksum(file),
    };
  }
  const manifest = {
    schema: 1,
    sequence,
    version,
    desktop: await desktopCompatibility(),
    platform,
    compose: composeText,
    compose_sha256: digest(composeText),
    services,
    images,
  };
  await writeFile(
    join(destination, "manifest.json"),
    `${JSON.stringify(manifest, null, 2)}\n`,
  );
  await verify();
}
const operation = process.argv[2];
if (operation === "prepare") await prepare();
else if (operation === "verify") await verify();
else throw new Error("Use resources.mjs prepare|verify");
