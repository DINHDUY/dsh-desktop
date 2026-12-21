import { spawn } from "node:child_process";
import { appendFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const record = join(root, "resources/tools/release-build.json");
async function run(args, input) {
  const connection = process.env.DSH_PODMAN_CONNECTION
    ? ["--connection", process.env.DSH_PODMAN_CONNECTION]
    : [];
  return new Promise((resolvePromise, reject) => {
    const child = spawn(
      process.env.DSH_TEST_PODMAN || "podman",
      [...connection, ...args],
      {
        stdio: [input ? "pipe" : "ignore", "inherit", "inherit"],
      },
    );
    if (input) child.stdin.end(input);
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error(`Release image ${args[0]} failed`)),
    );
  });
}
if (process.argv[2] === "cleanup") {
  await rm(process.env.REGISTRY_AUTH_FILE, { force: true });
  let value;
  try {
    value = JSON.parse(await readFile(record, "utf8"));
  } catch {
    /* An early failure may not have allocated an image tag. */
  }
  if (value) {
    await run(["image", "rm", value.tag]);
    if (value.guardTag) await run(["image", "rm", value.guardTag]);
    await rm(record);
  }
} else {
  const owner = process.env.DSH_GITHUB_OWNER?.toLowerCase();
  const name = process.env.DSH_IMAGE_NAME;
  const suffix = process.env.DSH_BUILD_SUFFIX;
  if (
    ![owner, name, suffix].every((v) =>
      /^[a-z0-9][a-z0-9_-]{0,79}$/u.test(v || ""),
    ) ||
    !["linux/arm64", "linux/amd64"].includes(process.env.DSH_IMAGE_PLATFORM)
  )
    throw new Error(
      "Set lowercase registry owner/image, a unique build suffix and architecture",
    );
  const arch = process.env.DSH_IMAGE_PLATFORM.split("/")[1];
  const tag = `ghcr.io/${owner}/${name}:build-${suffix}-${arch}`;
  // The namespace guard is built from this repository, never the sandbox
  // source, and is published alongside the product image.
  const guardTag = `ghcr.io/${owner}/${name}-guard:build-${suffix}-${arch}`;
  await mkdir(dirname(record), { recursive: true });
  await writeFile(record, JSON.stringify({ tag, guardTag }));
  if (!process.env.DSH_REGISTRY_TOKEN)
    throw new Error("Registry publication credential is missing");
  await run(
    [
      "login",
      "ghcr.io",
      "--username",
      process.env.DSH_REGISTRY_USER,
      "--password-stdin",
    ],
    process.env.DSH_REGISTRY_TOKEN,
  );
  await run([
    "build",
    "--platform",
    process.env.DSH_IMAGE_PLATFORM,
    "--tag",
    tag,
    "source-sandbox",
  ]);
  const digestFile = join(root, "resources/tools/published-digest");
  await run(["push", "--digestfile", digestFile, tag]);
  const digest = (await readFile(digestFile, "utf8")).trim();
  if (!/^sha256:[0-9a-f]{64}$/u.test(digest))
    throw new Error("Registry did not return an immutable platform digest");
  process.env.DSH_IMAGE_REPOSITORY = `ghcr.io/${owner}/${name}@${digest}`;
  // Resolve the published platform manifest in the local store before export;
  // pushing a build tag does not guarantee its RepoDigests are populated.
  await run([
    "pull",
    "--platform",
    process.env.DSH_IMAGE_PLATFORM,
    process.env.DSH_IMAGE_REPOSITORY,
  ]);
  if (process.env.GITHUB_ENV)
    await appendFile(
      process.env.GITHUB_ENV,
      `DSH_IMAGE_REPOSITORY=${process.env.DSH_IMAGE_REPOSITORY}\n`,
    );
  // Build, publish and resolve the guard image identically.
  await run([
    "build",
    "--platform",
    process.env.DSH_IMAGE_PLATFORM,
    "--tag",
    guardTag,
    "-f",
    join(root, "guard", "Containerfile"),
    join(root, "guard"),
  ]);
  await run(["push", "--digestfile", digestFile, guardTag]);
  const guardDigest = (await readFile(digestFile, "utf8")).trim();
  if (!/^sha256:[0-9a-f]{64}$/u.test(guardDigest))
    throw new Error("Registry did not return an immutable guard digest");
  process.env.DSH_GUARD_IMAGE_REPOSITORY = `ghcr.io/${owner}/${name}-guard@${guardDigest}`;
  await run([
    "pull",
    "--platform",
    process.env.DSH_IMAGE_PLATFORM,
    process.env.DSH_GUARD_IMAGE_REPOSITORY,
  ]);
  if (process.env.GITHUB_ENV)
    await appendFile(
      process.env.GITHUB_ENV,
      `DSH_GUARD_IMAGE_REPOSITORY=${process.env.DSH_GUARD_IMAGE_REPOSITORY}\n`,
    );
  await new Promise((resolvePromise, reject) => {
    const child = spawn(
      process.execPath,
      [join(root, "scripts/resources.mjs"), "prepare"],
      { stdio: "inherit", env: process.env },
    );
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error("Release archive preparation failed")),
    );
  });
}
