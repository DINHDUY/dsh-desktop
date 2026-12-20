import { createHash } from "node:crypto";
import {
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { recordIdentity } from "../scripts/native-release.mjs";
import { assemble } from "../scripts/pages-site.mjs";
import {
  prepare as prepareDescriptor,
  serialize,
  verify as verifyDescriptor,
} from "../scripts/release-descriptor.mjs";

const root = process.cwd();
let fixture;
let descriptorEnv;
let descriptorIdentity;
const publicManifest = {
  podman: {
    url: "https://example.com/p.pkg",
    sha256: "a".repeat(64),
    filename: "p.pkg",
  },
  tools: {
    url: "https://example.com/t.tar",
    sha256: "c".repeat(64),
    filename: "t.tar",
  },
  machine: {
    url: "https://example.com/m.raw",
    sha256: "b".repeat(64),
    filename: "m.raw",
  },
};

beforeAll(async () => {
  fixture = await mkdtemp(join(tmpdir(), "dsh-readiness-"));
  // prepare() validates the release version against the checked-out manifests.
  await copyFile(join(root, "package.json"), join(fixture, "package.json"));
  const compose = await readFile(join(root, "resources/source-compose.yml"));
  const key = Buffer.alloc(32, 3).toString("base64");
  descriptorEnv = {
    DSH_DESKTOP_COMMIT: "c".repeat(40),
    DSH_NATIVE_VERSION: JSON.parse(
      await readFile(join(root, "package.json"), "utf8"),
    ).version,
    DSH_CONTAINER_VERSION: "release-1",
    DSH_RELEASE_SEQUENCE: "2",
    DSH_SANDBOX_REPOSITORY: "owner/sandbox",
    DSH_SANDBOX_REVISION: "d".repeat(40),
    DSH_GITHUB_OWNER: "example",
    DSH_GITHUB_REPOSITORY: "dsh",
    DSH_IMAGE_NAME: "dsh-image",
    DSH_NATIVE_PUBLIC_KEY: key,
    DSH_CONTAINER_PUBLIC_KEY: key,
    DSH_SANDBOX_COMPOSE: join(root, "resources/source-compose.yml"),
    DSH_SANDBOX_COMPOSE_SHA256: createHash("sha256")
      .update(compose)
      .digest("hex"),
    DSH_NATIVE_UPDATE_URL: "https://example.github.io/n.json",
    DSH_CONTAINER_UPDATE_URL: "https://example.github.io/c.json",
    DSH_RUNTIME_MACOS_ARM64: JSON.stringify(publicManifest),
    DSH_RUNTIME_MACOS_AMD64: JSON.stringify(publicManifest),
    DSH_RUNTIME_WINDOWS_AMD64: JSON.stringify(publicManifest),
    DSH_RUNTIME_LINUX_AMD64: JSON.stringify(publicManifest),
    DSH_RUNTIME_LINUX_ARM64: JSON.stringify(publicManifest),
  };
  const result = await prepareDescriptor(descriptorEnv, fixture);
  descriptorIdentity = result.identity;
});
afterAll(async () => {
  await rm(fixture, { recursive: true, force: true });
});

describe("release descriptor", () => {
  it("binds every validated input into one deterministic identity", async () => {
    const bytes = await readFile(join(fixture, "dist/release-descriptor.json"));
    const checked = await verifyDescriptor(
      { DSH_DESCRIPTOR_SHA256: descriptorIdentity },
      fixture,
    );
    expect(checked.descriptor.sandbox.revision).toBe("d".repeat(40));
    expect(checked.descriptor.native_targets).toHaveLength(5);
    expect(serialize(checked.descriptor)).toBe(bytes.toString("utf8"));
  });

  it("refuses a descriptor whose bytes conflict with the declared identity", async () => {
    await expect(
      verifyDescriptor({ DSH_DESCRIPTOR_SHA256: "0".repeat(64) }, fixture),
    ).rejects.toThrow("SHA-256");
  });

  it("refuses a native version that disagrees with the checked-out manifests", async () => {
    await expect(
      prepareDescriptor(
        { ...descriptorEnv, DSH_NATIVE_VERSION: "9.9.9" },
        fixture,
      ),
    ).rejects.toThrow("package.json");
  });

  it("refuses a compose checkout that disagrees with the pinned checksum", async () => {
    await expect(
      prepareDescriptor(
        { ...descriptorEnv, DSH_SANDBOX_COMPOSE_SHA256: "f".repeat(64) },
        fixture,
      ),
    ).rejects.toThrow("pinned checksum");
  });

  it("refuses credentials or bearer URLs in the descriptor", async () => {
    await expect(
      prepareDescriptor(
        {
          ...descriptorEnv,
          DSH_NATIVE_UPDATE_URL: "https://u:p@example.com/c",
        },
        fixture,
      ),
    ).rejects.toThrow("credential-free HTTPS");
  });
});

const manifestVersion = JSON.parse(
  (await readFile(join(root, "package.json"), "utf8")).toString(),
).version;

describe("candidate records", () => {
  it("refuses publication without a complete candidate matrix", async () => {
    // A skipped or cancelled matrix result leaves records missing; publication
    // is blocked even before inspecting any artifact bytes.
    const directory = join(fixture, "incomplete");
    await mkdir(directory, { recursive: true });
    await expect(
      recordIdentity(directory, {
        descriptorSha256: descriptorIdentity,
        commit: descriptorEnv.DSH_DESKTOP_COMMIT,
        version: manifestVersion,
      }),
    ).rejects.toThrow("candidate record for darwin-aarch64");
  });

  it("refuses a stale candidate record from another release identity", async () => {
    await writeFile(
      join(fixture, "darwin-aarch64.json"),
      JSON.stringify({ target: "darwin-aarch64", files: [] }),
    );
    await expect(
      recordIdentity(
        fixture,
        {
          descriptorSha256: descriptorIdentity,
          commit: descriptorEnv.DSH_DESKTOP_COMMIT,
          version: manifestVersion,
        },
        ["darwin-aarch64"],
      ),
    ).rejects.toThrow("Stale or conflicting candidate record");
  });
});

describe("Pages site assembly", () => {
  it("refuses incomplete or unsigned channels", async () => {
    await mkdir(join(fixture, "scripts"), { recursive: true });
    await writeFile(
      join(fixture, "scripts", "pages-landing.html"),
      "<!doctype html>\n",
    );
    await expect(assemble(fixture)).rejects.toThrow();
    // A five-target native channel without a signed container envelope.
    await mkdir(join(fixture, "dist"), { recursive: true });
    const platforms = {};
    for (const target of [
      "darwin-aarch64",
      "darwin-x86_64",
      "windows-x86_64",
      "linux-x86_64",
      "linux-aarch64",
    ])
      platforms[target] = { url: `https://x/${target}`, signature: "s" };
    await writeFile(
      join(fixture, "dist/native-channel.json"),
      JSON.stringify({ version: "1.0.1", platforms }),
    );
    await expect(assemble(fixture)).rejects.toThrow("container-channel.json");
  });

  it("assembles the site exactly once from verified channels", async () => {
    await writeFile(
      join(fixture, "dist/container-channel.json"),
      JSON.stringify({ payload: "cGF5bG9hZA==", signature: "cz==" }),
    );
    const manifest = await assemble(fixture);
    expect(Object.keys(manifest).sort()).toEqual([
      "container-channel.json",
      "index.html",
      "native-channel.json",
    ]);
    const site = JSON.parse(
      await readFile(join(fixture, "dist/site/site-manifest.json"), "utf8"),
    );
    expect(site.schema).toBe(1);
  });
});
