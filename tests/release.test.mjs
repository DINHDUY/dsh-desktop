import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { bundledResources, configure } from "../scripts/release.mjs";

const nativePlatform =
  process.arch === "arm64"
    ? "linux/arm64"
    : process.arch === "x64"
      ? "linux/amd64"
      : "unsupported";
const expectedTargets =
  process.platform === "darwin"
    ? ["app", "dmg"]
    : process.platform === "win32"
      ? ["nsis"]
      : ["appimage"];

let root;
async function scaffold(manifest) {
  const dir = await mkdtemp(join(tmpdir(), "dsh-release-configure-"));
  await mkdir(join(dir, "resources/releases"), { recursive: true });
  await mkdir(join(dir, "src-tauri"), { recursive: true });
  await writeFile(
    join(dir, "resources/releases/manifest.json"),
    JSON.stringify({
      schema: 1,
      platform: manifest?.platform ?? nativePlatform,
      images: manifest?.images ?? {
        harness: {
          registry: `localhost/deepseek-harness@sha256:${"a".repeat(64)}`,
        },
      },
    }),
  );
  return dir;
}
async function writtenConfig(dir) {
  return JSON.parse(
    await readFile(join(dir, "src-tauri/tauri.release.conf.json"), "utf8"),
  );
}

beforeAll(async () => {
  root = await scaffold();
});
afterAll(async () => {
  await rm(root, { recursive: true, force: true });
});

describe("release:configure", () => {
  it("writes a development installer configuration without release signing inputs", async () => {
    await configure({ DSH_DEVELOPMENT: "1" }, root);
    const written = await writtenConfig(root);
    expect(written.bundle.targets).toEqual(expectedTargets);
    expect(written.bundle.createUpdaterArtifacts).toBe(false);
    expect(written.plugins).toBeUndefined();
  });

  it("development installers reject published GHCR images", async () => {
    const dir = await scaffold({
      images: {
        harness: {
          registry: `ghcr.io/example/harness@sha256:${"b".repeat(64)}`,
        },
      },
    });
    try {
      await expect(configure({ DSH_DEVELOPMENT: "1" }, dir)).rejects.toThrow(
        "Development installers require local development images",
      );
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("keeps release configuration gated on signing inputs without DSH_DEVELOPMENT", async () => {
    await expect(configure({}, root)).rejects.toThrow(
      "Required release input is missing: DSH_GITHUB_OWNER",
    );
  });

  it("bundles only the release's verified resources and drops the base directory mapping", async () => {
    const dir = await mkdtemp(join(tmpdir(), "dsh-release-resources-"));
    try {
      for (const name of [
        "notices",
        "releases/1-0-0",
        "source-compose.yml",
        "updates.json",
        "runtime.json",
      ])
        await mkdir(join(dir, name), { recursive: true });
      await writeFile(join(dir, "releases/manifest.json"), "{}\n");
      const resources = await bundledResources({ version: "1-0-0" }, dir);
      // The whole-directory base mapping must be removed by the JSON patch.
      expect(resources["../resources/"]).toBeNull();
      expect(resources["../resources/source-compose.yml"]).toBe(
        "resources/source-compose.yml",
      );
      expect(resources["../resources/releases/1-0-0"]).toBe(
        "resources/releases/1-0-0",
      );
      // Nothing beyond the curated set is bundled: no whole-directory copy,
      // no other release versions, no tools.
      expect(Object.keys(resources)).toHaveLength(7);
      expect(Object.keys(resources).some((key) => key.includes("tools"))).toBe(
        false,
      );
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  it("rejects resources prepared for a foreign architecture", async () => {
    const dir = await scaffold({ platform: "solaris/sparc" });
    try {
      await expect(configure({ DSH_DEVELOPMENT: "1" }, dir)).rejects.toThrow(
        "native architecture",
      );
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
