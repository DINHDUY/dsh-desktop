import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { expect, it } from "vitest";
import { verifyArtifact } from "../scripts/native-release.mjs";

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
