import { createHash, createPublicKey, verify } from "node:crypto";
import { createReadStream } from "node:fs";
import {
  copyFile,
  mkdir,
  readdir,
  readFile,
  stat,
  writeFile,
} from "node:fs/promises";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { verify as verifyDescriptor } from "./release-descriptor.mjs";

const project = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const targets = [
  "darwin-aarch64",
  "darwin-x86_64",
  "windows-x86_64",
  "linux-aarch64",
  "linux-x86_64",
];
/** Verify Tauri/minisign artifact bytes, global signature and signed version before publishing. */
export async function verifyArtifact(
  file,
  signatureText,
  publicKeyText,
  version,
) {
  const keyLines = Buffer.from(publicKeyText, "base64")
    .toString("utf8")
    .trim()
    .split(/\r?\n/u);
  const lines = Buffer.from(signatureText, "base64")
    .toString("utf8")
    .trim()
    .split(/\r?\n/u);
  const key = Buffer.from(keyLines[1] || "", "base64");
  const signature = Buffer.from(lines[1] || "", "base64");
  if (
    key.length !== 42 ||
    signature.length !== 74 ||
    key.subarray(0, 2).toString() !== "Ed" ||
    signature.subarray(0, 2).toString() !== "ED" ||
    !key.subarray(2, 10).equals(signature.subarray(2, 10)) ||
    !lines[2]?.startsWith("trusted comment: ")
  )
    throw new Error("Invalid native signing key or signature format");
  const publicKey = createPublicKey({
    key: Buffer.concat([
      Buffer.from("302a300506032b6570032100", "hex"),
      key.subarray(10),
    ]),
    format: "der",
    type: "spki",
  });
  const hash = createHash("blake2b512");
  for await (const bytes of createReadStream(file)) hash.update(bytes);
  const comment = lines[2].slice("trusted comment: ".length);
  const global = Buffer.from(lines[3] || "", "base64");
  if (
    !verify(null, hash.digest(), publicKey, signature.subarray(10)) ||
    !verify(
      null,
      Buffer.concat([signature.subarray(10), Buffer.from(comment)]),
      publicKey,
      global,
    )
  )
    throw new Error("Native updater artifact signature is invalid");
  const signedVersion = comment
    .split("\t")
    .find((part) => part.startsWith("version:"))
    ?.slice(8);
  if (signedVersion !== version)
    throw new Error(
      "Native updater signature does not bind the announced version",
    );
}
async function checksum(file) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
}
/** Candidate build record: binds each published artifact to the descriptor, commit and verified bytes. */
export async function recordIdentity(
  directory,
  { descriptorSha256, commit, version },
  accepted = targets,
) {
  if (!Array.isArray(accepted) || accepted.length === 0)
    throw new Error("Candidate verification requires at least one target");
  const records = [];
  for (const target of accepted) {
    if (!targets.includes(target))
      throw new Error("Unsupported native release target");
    const path = join(directory, `${target}.json`);
    let record;
    try {
      record = JSON.parse(await readFile(path, "utf8"));
    } catch {
      throw new Error(
        `Publication gate requires the candidate record for ${target}`,
      );
    }
    if (
      record.target !== target ||
      record.version !== version ||
      record.descriptor_sha256 !== descriptorSha256 ||
      !/^[0-9a-f]{64}$/u.test(record.descriptor_sha256 || "") ||
      record.commit !== commit
    )
      throw new Error(
        `Stale or conflicting candidate record: ${target} does not belong to this release identity`,
      );
    if (!Array.isArray(record.files) || record.files.length === 0)
      throw new Error(`Candidate record has no artifact inventory: ${target}`);
    for (const entry of record.files) {
      if (
        basename(entry.file) !== entry.file ||
        !/^[0-9a-f]{64}$/u.test(entry.sha256 || "") ||
        !Number.isSafeInteger(entry.bytes) ||
        entry.bytes < 1
      )
        throw new Error(
          `Invalid candidate artifact entry: ${target}/${entry.file}`,
        );
      const bytes = Buffer.from(
        await readFile(join(directory, entry.file)),
      ).length;
      if (bytes !== entry.bytes)
        throw new Error(
          `Candidate artifact size changed after recording: ${target}/${entry.file}`,
        );
      if ((await checksum(join(directory, entry.file))) !== entry.sha256)
        throw new Error(
          `Candidate artifact checksum mismatch: ${target}/${entry.file}`,
        );
    }
    const updater = record.files.find((entry) =>
      entry.file.endsWith(
        target.startsWith("darwin")
          ? ".app.tar.gz"
          : target.startsWith("windows")
            ? ".exe"
            : ".AppImage",
      ),
    );
    if (!updater)
      throw new Error(`Candidate record has no updater artifact: ${target}`);
    await verifyArtifact(
      join(directory, updater.file),
      record.signature,
      process.env.DSH_NATIVE_PUBLIC_KEY,
      version,
    );
    records.push(record);
  }
  return records;
}
async function files(directory) {
  const result = [];
  for (const item of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, item.name);
    if (item.isDirectory() && !item.name.endsWith(".app"))
      result.push(...(await files(path)));
    else if (item.isFile()) result.push(path);
  }
  return result;
}
export async function collect(
  directory,
  destination,
  target,
  publicKey,
  version,
  identity = {},
) {
  if (!targets.includes(target))
    throw new Error("Unsupported native release target");
  const paths = await files(directory);
  const extension = target.startsWith("darwin")
    ? ".app.tar.gz"
    : target.startsWith("windows")
      ? ".exe"
      : ".AppImage";
  const candidates = paths.filter(
    (file) => file.endsWith(extension) && paths.includes(`${file}.sig`),
  );
  if (candidates.length !== 1)
    throw new Error(
      "Each native target requires exactly one signed updater artifact",
    );
  await mkdir(destination, { recursive: true });
  const updater = candidates[0];
  if ((await stat(updater)).size >= 2 * 1024 * 1024 * 1024)
    throw new Error(
      "Native updater artifact exceeds GitHub's per-asset size limit",
    );
  const signature = (await readFile(`${updater}.sig`, "utf8")).trim();
  await verifyArtifact(updater, signature, publicKey, version);
  const name = `DSH-Desktop-${version}-${target}${extension}`;
  await copyFile(updater, join(destination, name));
  await copyFile(`${updater}.sig`, join(destination, `${name}.sig`));
  const distribution = [];
  for (const file of paths.filter((p) => /\.(dmg|deb|rpm|msi)$/u.test(p))) {
    const published = `DSH-Desktop-${version}-${target}-${basename(file)}`;
    await copyFile(file, join(destination, published));
    distribution.push({
      file: published,
      kind: /\.(dmg|exe|AppImage)$/u.test(published) ? "installer" : "package",
      bytes: (await stat(join(destination, published))).size,
      sha256: await checksum(join(destination, published)),
    });
  }
  // The record binds every distributed file to this release's descriptor identity.
  await writeFile(
    join(destination, `${target}.json`),
    JSON.stringify({
      target,
      version,
      commit: identity.commit ?? null,
      descriptor_sha256: identity.descriptorSha256 ?? null,
      file: name,
      signature,
      bytes: (await stat(updater)).size,
      files: [
        {
          file: name,
          kind: "updater",
          bytes: (await stat(updater)).size,
          sha256: await checksum(updater),
        },
        {
          file: `${name}.sig`,
          kind: "signature",
          bytes: (await stat(join(destination, `${name}.sig`))).size,
          sha256: await checksum(join(destination, `${name}.sig`)),
        },
        ...distribution,
      ],
    }),
  );
}
export async function metadata(
  directory,
  destination,
  publicKey,
  version,
  baseUrl,
  accepted = targets,
) {
  if (new URL(baseUrl).protocol !== "https:")
    throw new Error("Native release assets require HTTPS");
  if (!Array.isArray(accepted) || accepted.length === 0)
    throw new Error("Native metadata requires at least one target");
  const platforms = {};
  for (const target of accepted) {
    if (!targets.includes(target))
      throw new Error("Unsupported native release target");
    const record = JSON.parse(
      await readFile(join(directory, `${target}.json`), "utf8"),
    );
    if (
      record.target !== target ||
      record.version !== version ||
      basename(record.file) !== record.file ||
      (await stat(join(directory, record.file))).size !== record.bytes
    )
      throw new Error("Incomplete native release identity");
    await verifyArtifact(
      join(directory, record.file),
      record.signature,
      publicKey,
      version,
    );
    platforms[target] = {
      url: `${baseUrl.replace(/\/$/u, "")}/${encodeURIComponent(record.file)}`,
      signature: record.signature,
    };
  }
  await mkdir(dirname(destination), { recursive: true });
  await writeFile(
    destination,
    JSON.stringify({
      version,
      notes: "Desktop update",
      pub_date: new Date().toISOString(),
      platforms,
    }),
  );
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const version = JSON.parse(
    await readFile(join(project, "package.json"), "utf8"),
  ).version;
  const publicKey = process.env.DSH_NATIVE_PUBLIC_KEY;
  if (!publicKey) throw new Error("DSH_NATIVE_PUBLIC_KEY is required");
  if (process.argv[2] === "collect")
    await collect(
      join(project, "target/release/bundle"),
      join(project, "dist/native"),
      process.env.DSH_NATIVE_TARGET,
      publicKey,
      version,
      {
        commit: process.env.DSH_DESKTOP_COMMIT || null,
        descriptorSha256: process.env.DSH_DESCRIPTOR_SHA256 || null,
      },
    );
  else if (process.argv[2] === "records")
    await recordIdentity(resolve(process.argv[3]), {
      descriptorSha256: process.env.DSH_DESCRIPTOR_SHA256,
      commit: process.env.DSH_DESKTOP_COMMIT,
      version,
    });
  else if (process.argv[2] === "metadata") {
    const { descriptor } = await verifyDescriptor();
    await metadata(
      resolve(process.argv[3]),
      join(project, "dist/native-channel.json"),
      publicKey,
      version,
      process.env.DSH_NATIVE_ASSET_BASE_URL ||
        `https://github.com/${process.env.DSH_GITHUB_OWNER}/${process.env.DSH_GITHUB_REPOSITORY}/releases/download/v${version}`,
      descriptor.native_targets,
    );
  } else
    throw new Error(
      "Use native-release.mjs collect|metadata <artifact-directory>",
    );
}
