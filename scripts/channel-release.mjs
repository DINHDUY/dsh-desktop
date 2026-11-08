import { spawn } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
if (!process.env.DSH_CONTAINER_SIGNING_KEY)
  throw new Error("Container signing key is missing");
const directory = await mkdtemp(join(tmpdir(), "dsh-channel-key-"));
try {
  const file = join(directory, "key.pem");
  await writeFile(file, process.env.DSH_CONTAINER_SIGNING_KEY, { mode: 0o600 });
  await new Promise((resolvePromise, reject) => {
    const env = { ...process.env, DSH_CONTAINER_SIGNING_KEY_FILE: file };
    delete env.DSH_CONTAINER_SIGNING_KEY;
    const child = spawn(
      process.execPath,
      [
        "scripts/release.mjs",
        "metadata",
        "release-images/images-arm64/manifest.json",
        "release-images/images-amd64/manifest.json",
      ],
      { env, stdio: "inherit" },
    );
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error("Coherent metadata signing failed")),
    );
  });
} finally {
  await rm(directory, { recursive: true, force: true });
}
