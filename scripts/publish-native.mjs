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
import { verifyArtifact } from "./native-release.mjs";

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
  const assets = (await readdir("release-native"))
    .filter((name) => !name.endsWith(".json"))
    .map((name) => join("release-native", name));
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
        "Signed desktop installers and updater artifacts. Sessions remain in the dedicated Podman volume. Network exceptions migrated from the older all-ports list stay disabled as pending entries: open Settings and confirm a protocol and explicit ports for each one before any of them can be allowed.",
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
