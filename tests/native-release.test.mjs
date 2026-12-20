import { execFile } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { expect, it } from "vitest";
import {
  collect,
  recordIdentity,
  verifyArtifact,
} from "../scripts/native-release.mjs";

it("native publication verifies artifact bytes, signed comments and the announced version", async () => {
  const root = await mkdtemp(join(tmpdir(), "dsh-native-signature-"));
  try {
    const { privateKey, publicKey } = generateKeyPairSync("ed25519");
    const id = Buffer.alloc(8, 7);
    const bytes = Buffer.from("native updater fixture");
    const file = join(root, "fixture");
    await writeFile(file, bytes);
    const key = Buffer.from(
      `untrusted comment: fixture\n${Buffer.concat([Buffer.from("Ed"), id, publicKey.export({ format: "der", type: "spki" }).subarray(-32)]).toString("base64")}\n`,
    ).toString("base64");
    const comment = "timestamp:1\tfile:fixture\tversion:0.1.0";
    const signature = sign(
      null,
      createHash("blake2b512").update(bytes).digest(),
      privateKey,
    );
    const global = sign(
      null,
      Buffer.concat([signature, Buffer.from(comment)]),
      privateKey,
    );
    const text = `untrusted comment: fixture\n${Buffer.concat([Buffer.from("ED"), id, signature]).toString("base64")}\ntrusted comment: ${comment}\n${global.toString("base64")}\n`;
    const encoded = Buffer.from(text).toString("base64");
    await verifyArtifact(file, encoded, key, "0.1.0");
    await expect(verifyArtifact(file, encoded, key, "0.2.0")).rejects.toThrow(
      "announced version",
    );
    await expect(
      verifyArtifact(
        file,
        Buffer.from(text.replace("version:0.1.0", "version:0.2.0")).toString(
          "base64",
        ),
        key,
        "0.2.0",
      ),
    ).rejects.toThrow("signature is invalid");
    await writeFile(file, "tampered artifact");
    await expect(verifyArtifact(file, encoded, key, "0.1.0")).rejects.toThrow(
      "signature is invalid",
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
it("the pinned Tauri signer produces version-bound signatures accepted by the publisher", async () => {
  const root = await mkdtemp(join(tmpdir(), "dsh-tauri-signer-"));
  const env = { ...process.env };
  for (const name of [
    "TAURI_SIGNING_PRIVATE_KEY",
    "TAURI_SIGNING_PRIVATE_KEY_PATH",
    "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
  ])
    delete env[name];
  const run = async (args) => {
    try {
      await promisify(execFile)(
        process.execPath,
        ["node_modules/@tauri-apps/cli/tauri.js", "signer", ...args],
        { env, timeout: 20000 },
      );
    } catch {
      throw new Error("Pinned Tauri signer failed for the isolated fixture");
    }
  };
  try {
    const key = join(root, "key");
    const artifact = join(root, "fixture");
    await writeFile(artifact, "native signer interoperability fixture");
    await run(["generate", "--ci", "-w", key]);
    await run([
      "sign",
      "-f",
      key,
      "-p",
      "",
      "--app-version",
      "0.1.0",
      artifact,
    ]);
    await verifyArtifact(
      artifact,
      (await readFile(`${artifact}.sig`, "utf8")).trim(),
      (await readFile(`${key}.pub`, "utf8")).trim(),
      "0.1.0",
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("collect binds every distributed file into a descriptor-identity candidate record", async () => {
  const root = await mkdtemp(join(tmpdir(), "dsh-native-collect-"));
  const env = { ...process.env };
  for (const name of [
    "TAURI_SIGNING_PRIVATE_KEY",
    "TAURI_SIGNING_PRIVATE_KEY_PATH",
    "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
  ])
    delete env[name];
  const run = async (args) => {
    try {
      await promisify(execFile)(
        process.execPath,
        ["node_modules/@tauri-apps/cli/tauri.js", "signer", ...args],
        { env, timeout: 20000 },
      );
    } catch {
      throw new Error("Pinned Tauri signer failed for the isolated fixture");
    }
  };
  const savedKey = process.env.DSH_NATIVE_PUBLIC_KEY;
  try {
    const key = join(root, "key");
    const bundle = join(root, "bundle", "macos");
    await mkdir(bundle, { recursive: true });
    const artifact = join(bundle, "DSH Desktop.app.tar.gz");
    await writeFile(artifact, "candidate updater fixture");
    await writeFile(
      join(bundle, "DSH Desktop.dmg"),
      "candidate installer fixture",
    );
    await run(["generate", "--ci", "-w", key]);
    await run([
      "sign",
      "-f",
      key,
      "-p",
      "",
      "--app-version",
      "0.1.0",
      artifact,
    ]);
    const destination = join(root, "release-native");
    await collect(
      bundle,
      destination,
      "darwin-aarch64",
      (await readFile(`${key}.pub`, "utf8")).trim(),
      "0.1.0",
      { commit: "c".repeat(40), descriptorSha256: "a".repeat(64) },
    );
    const record = JSON.parse(
      await readFile(join(destination, "darwin-aarch64.json"), "utf8"),
    );
    expect(record.commit).toBe("c".repeat(40));
    expect(record.descriptor_sha256).toBe("a".repeat(64));
    expect(record.files.map((entry) => entry.kind).sort()).toEqual([
      "installer",
      "signature",
      "updater",
    ]);
    process.env.DSH_NATIVE_PUBLIC_KEY = (
      await readFile(`${key}.pub`, "utf8")
    ).trim();
    const records = await recordIdentity(
      destination,
      {
        descriptorSha256: "a".repeat(64),
        commit: "c".repeat(40),
        version: "0.1.0",
      },
      ["darwin-aarch64"],
    );
    expect(records).toHaveLength(1);
    // A record collected without the release identity cannot gate publication.
    await expect(
      recordIdentity(
        destination,
        {
          descriptorSha256: "b".repeat(64),
          commit: "c".repeat(40),
          version: "0.1.0",
        },
        ["darwin-aarch64"],
      ),
    ).rejects.toThrow("Stale or conflicting candidate record");
  } finally {
    if (savedKey === undefined) delete process.env.DSH_NATIVE_PUBLIC_KEY;
    else process.env.DSH_NATIVE_PUBLIC_KEY = savedKey;
    await rm(root, { recursive: true, force: true });
  }
});
