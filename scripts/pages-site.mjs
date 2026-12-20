import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

// One coordinated Pages writer: the site is assembled exactly once, from the
// verified channel files, and its digest is published for post-deployment
// byte-for-byte comparison against the live site.
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");

export async function assemble(projectRoot = root) {
  // The site landing page lives with the publication tooling, not in the static
  // app source root, so the Pages artifact is fully generated.
  const read = async (file) => {
    try {
      return await readFile(join(projectRoot, file), "utf8");
    } catch {
      throw new Error(`The verified release site input is missing: ${file}`);
    }
  };
  const index = await read("scripts/pages-landing.html");
  const native = JSON.parse(await read("dist/native-channel.json"));
  const container = JSON.parse(await read("dist/container-channel.json"));
  if (
    !/^\d+\.\d+\.\d+$/u.test(native.version) ||
    !native.platforms ||
    Object.keys(native.platforms).length !== 5
  )
    throw new Error("The native channel is not a complete five-target release");
  if (container.payload === undefined || !container.signature)
    throw new Error("The container channel is missing its signed envelope");
  const files = {
    "index.html": Buffer.from(index),
    "native-channel.json": Buffer.from(`${JSON.stringify(native, null, 2)}\n`),
    "container-channel.json": Buffer.from(
      `${JSON.stringify(container, null, 2)}\n`,
    ),
  };
  const manifest = {};
  for (const [name, bytes] of Object.entries(files)) {
    await mkdir(join(projectRoot, "dist/site"), { recursive: true });
    await writeFile(join(projectRoot, "dist/site", name), bytes);
    manifest[name] = digest(bytes);
  }
  // The manifest travels with the site artifact so post-deployment comparison
  // re-verifies the exact deployed bytes. It publishes harmless checksums only.
  await writeFile(
    join(projectRoot, "dist/site/site-manifest.json"),
    `${JSON.stringify({ schema: 1, files: manifest }, null, 2)}\n`,
  );
  return manifest;
}

/** Compare the live deployed site byte-for-byte against the verified artifact. */
export async function compare(baseUrl, projectRoot = root) {
  const manifest = JSON.parse(
    await readFile(join(projectRoot, "dist/site/site-manifest.json"), "utf8"),
  );
  if (manifest.schema !== 1) throw new Error("Unsupported site manifest");
  const base = new URL(baseUrl);
  if (base.protocol !== "https:")
    throw new Error("The live site must be HTTPS");
  for (const [name, expected] of Object.entries(manifest.files)) {
    const response = await fetch(new URL(name, base), {
      signal: AbortSignal.timeout(60000),
    });
    if (!response.ok) throw new Error(`Live site file is unavailable: ${name}`);
    const bytes = Buffer.from(await response.arrayBuffer());
    const local = await readFile(join(projectRoot, "dist/site", name));
    if (digest(bytes) !== expected || !bytes.equals(local))
      throw new Error(
        `Live site does not match the verified artifact: ${name}`,
      );
  }
  return Object.keys(manifest.files);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv[2] === "compare") {
    console.log(
      `Live site verified (${(await compare(process.argv[3])).length} files)`,
    );
  } else if (process.argv[2] !== "assemble") {
    throw new Error("Use pages-site.mjs assemble|compare <url>");
  } else {
    const manifest = await assemble();
    if (process.env.GITHUB_OUTPUT)
      await writeFile(
        process.env.GITHUB_OUTPUT,
        `site_sha256=${digest(Buffer.from(JSON.stringify(manifest)))}\n`,
      );
    console.log("Pages site assembled from the verified channel files");
  }
}
