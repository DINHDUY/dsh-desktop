import { spawn } from "node:child_process";
import { createWriteStream } from "node:fs";
import {
  copyFile,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { recordIdentity, verifyArtifact } from "./native-release.mjs";
import { verify as verifyDescriptor } from "./release-descriptor.mjs";

const channel = JSON.parse(await readFile("dist/native-channel.json", "utf8"));
const repository = `${process.env.DSH_GITHUB_OWNER}/${process.env.DSH_GITHUB_REPOSITORY}`;
if (
  !/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/u.test(repository) ||
  !/^\d+\.\d+\.\d+$/u.test(channel.version)
)
  throw new Error("Invalid native publication destination or version");
if (process.argv[2] === "verify") {
  const temporary = await mkdtemp(join(tmpdir(), "dsh-published-native-"));
  try {
    for (const [target, value] of Object.entries(channel.platforms)) {
      if (
        !value.url.startsWith(
          `https://github.com/${repository}/releases/download/v${channel.version}/`,
        )
      )
        throw new Error(
          "Native publication URL does not match the release destination",
        );
      const response = await fetch(value.url, {
        signal: AbortSignal.timeout(600000),
      });
      if (
        !response.ok ||
        !response.body ||
        Number(response.headers.get("content-length")) > 2 * 1024 * 1024 * 1024
      )
        throw new Error(
          "Published native artifact is unavailable or exceeds GitHub's asset limit",
        );
      const file = join(temporary, target);
      await pipeline(Readable.fromWeb(response.body), createWriteStream(file));
      await verifyArtifact(
        file,
        value.signature,
        process.env.DSH_NATIVE_PUBLIC_KEY,
        channel.version,
      );
    }
    await mkdir("dist/channels", { recursive: true });
    await copyFile(
      "dist/native-channel.json",
      "dist/channels/native-channel.json",
    );
    await copyFile(
      "dist/container-channel.json",
      "dist/channels/container-channel.json",
    );
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
} else {
  // Publication is impossible unless every target has a candidate record tied to
  // this release's descriptor identity, commit and version, and its bytes plus
  // updater signature still verify. A skipped, cancelled or stale matrix result
  // shows up here as a missing or conflicting record. Recorded distribution
  // files are the only assets that reach the public release.
  // unexpected in the collected directory can ship.
  const { descriptor } = await verifyDescriptor();
  if (
    descriptor.desktop.version !== channel.version ||
    !Array.isArray(descriptor.native_targets) ||
    descriptor.native_targets.length === 0
  )
    throw new Error("Native publication does not match the release descriptor");
  const records = await recordIdentity(
    "release-native",
    {
      descriptorSha256: process.env.DSH_DESCRIPTOR_SHA256,
      commit: process.env.DSH_DESKTOP_COMMIT,
      version: channel.version,
    },
    descriptor.native_targets,
  );
  const recorded = new Set(
    records.flatMap((record) => record.files.map((entry) => entry.file)),
  );
  for (const name of await readdir("release-native"))
    if (!name.endsWith(".json") && !recorded.has(name))
      throw new Error(
        `Uncollected file cannot be published: ${name} is not part of any candidate record`,
      );
  const assets = [...recorded].map((name) => join("release-native", name));
  await new Promise((resolvePromise, reject) => {
    const child = spawn(
      "gh",
      [
        "release",
        "create",
        `v${channel.version}`,
        "--repo",
        repository,
        "--target",
        process.env.GITHUB_SHA,
        "--title",
        `DSH Desktop ${channel.version}`,
        "--notes",
        descriptor.suspended_targets?.length
          ? `Signed installer for ${descriptor.native_targets.join(", ")}. Temporarily suspended: ${descriptor.suspended_targets.join(", ")}. Update channels were not changed. Sessions remain in the dedicated Podman volume.`
          : "Signed desktop installers and updater artifacts. Sessions remain in the dedicated Podman volume. Network exceptions migrated from the older all-ports list stay disabled as pending entries: open Settings and confirm a protocol and explicit ports for each one before any of them can be allowed.",
        ...assets,
      ],
      { stdio: "inherit" },
    );
    child.once("error", reject);
    child.once("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(
            new Error(
              "Native release publication failed; update channels were not changed",
            ),
          ),
    );
  });
}
