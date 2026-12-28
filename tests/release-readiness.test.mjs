import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import YAML from "yaml";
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
  const nativeKey = Buffer.concat([
    Buffer.from("Ed"),
    Buffer.alloc(40, 3),
  ]).toString("base64");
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
    DSH_NATIVE_PUBLIC_KEY: Buffer.from(
      `untrusted comment: test public key\n${nativeKey}\n`,
    ).toString("base64"),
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
    expect(checked.descriptor.update_channels).toBe(true);
    expect(checked.descriptor.suspended_targets).toBeUndefined();
    expect(serialize(checked.descriptor)).toBe(bytes.toString("utf8"));
  });

  it("suspends Windows and Linux without publishing a partial update channel", async () => {
    const directory = await mkdtemp(join(tmpdir(), "dsh-macos-scope-"));
    try {
      await copyFile(
        join(root, "package.json"),
        join(directory, "package.json"),
      );
      const env = {
        ...descriptorEnv,
        DSH_NATIVE_TARGETS: "darwin-aarch64",
        DSH_REQUIRE_ACCEPTANCE: "false",
      };
      delete env.DSH_RUNTIME_MACOS_AMD64;
      delete env.DSH_RUNTIME_WINDOWS_AMD64;
      delete env.DSH_RUNTIME_LINUX_AMD64;
      delete env.DSH_RUNTIME_LINUX_ARM64;
      const result = await prepareDescriptor(env, directory);
      expect(result.descriptor.native_targets).toEqual(["darwin-aarch64"]);
      expect(result.descriptor.suspended_targets).toEqual([
        "darwin-x86_64",
        "windows-x86_64",
        "linux-x86_64",
        "linux-aarch64",
      ]);
      expect(result.descriptor.update_channels).toBe(false);
      expect(
        result.descriptor.runtime_manifests["windows-x86_64"],
      ).toBeUndefined();
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });

  it("refuses to skip acceptance for a complete five-target release", async () => {
    await expect(
      prepareDescriptor(
        { ...descriptorEnv, DSH_REQUIRE_ACCEPTANCE: "false" },
        fixture,
      ),
    ).rejects.toThrow("cannot skip acceptance");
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

  it("rejects a raw key where a Tauri public key is required", async () => {
    await expect(
      prepareDescriptor(
        {
          ...descriptorEnv,
          DSH_NATIVE_PUBLIC_KEY: Buffer.alloc(32).toString("base64"),
        },
        fixture,
      ),
    ).rejects.toThrow("DSH_NATIVE_PUBLIC_KEY");
  });

  it("reports the validated publish flag as a workflow output", async () => {
    const directory = await realpath(
      await mkdtemp(join(tmpdir(), "dsh-descriptor-cli-")),
    );
    try {
      await mkdir(join(directory, "scripts"));
      await copyFile(
        join(root, "package.json"),
        join(directory, "package.json"),
      );
      for (const file of ["release-descriptor.mjs", "runtime-delivery.mjs"])
        await copyFile(
          join(root, "scripts", file),
          join(directory, "scripts", file),
        );
      for (const publish of ["true", "false"]) {
        const output = join(directory, "github-output");
        await promisify(execFile)(
          process.execPath,
          [join(directory, "scripts/release-descriptor.mjs"), "prepare"],
          {
            env: {
              ...process.env,
              ...descriptorEnv,
              DSH_PUBLISH: publish,
              GITHUB_OUTPUT: output,
            },
          },
        );
        expect(await readFile(output, "utf8")).toContain(
          `publish=${publish}\n`,
        );
      }
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});

describe("build-only release workflow", () => {
  it("runs an executable present in the scratch feasibility image", async () => {
    const workflow = YAML.parse(
      await readFile(
        join(root, ".github/workflows/runner-feasibility.yml"),
        "utf8",
      ),
    );
    const step = workflow.jobs.feasibility.steps.find(
      (item) => item.name === "Build, export and import an image without root",
    );
    const copied = /COPY hello (\/[^\s\\']+)/u.exec(step.run);
    const executed = /podman run --rm \S+ (\/[^\s)]+)/u.exec(step.run);
    expect(copied?.[1]).toBeDefined();
    expect(executed?.[1]).toBe(copied?.[1]);
  });

  it("skips acceptance and prevents publication when build-only is selected", async () => {
    const workflow = YAML.parse(
      await readFile(join(root, ".github/workflows/release.yml"), "utf8"),
    );
    expect(workflow.on.workflow_dispatch.inputs.build_only.default).toBe(false);
    expect(workflow.jobs.acceptance.if).toContain("!inputs.build_only");
    // GitHub rejects dispatches whose job-level `if` uses the `matrix`
    // context; matrices must be built in a prior job and consumed via
    // fromJSON(needs.*.outputs.*).
    for (const [jobId, job] of Object.entries(workflow.jobs)) {
      expect(job.if ?? "", `${jobId} job-level if`).not.toContain("matrix.");
    }
    expect(workflow.jobs.candidates.strategy.matrix.include).toContain(
      "fromJSON(needs.prepare.outputs.native_matrix)",
    );
    expect(workflow.jobs.publish.needs).toContain("acceptance");
    expect(workflow.jobs.publish.if).toContain("!inputs.build_only");
    expect(workflow.jobs.publish.if).toContain(
      "needs.acceptance.result == 'success'",
    );
    expect(workflow.jobs.prepare.steps[0].if).toContain(
      "inputs.build_only && inputs.publish",
    );
    const steps = workflow.jobs.candidates.steps;
    const index = (name) => steps.findIndex((step) => step.name === name);
    expect(
      index("Import the Apple certificate into a temporary keychain"),
    ).toBeLessThan(index("Signed installer and updater artifacts"));
    expect(index("Signed installer and updater artifacts")).toBeLessThan(
      index(
        "Verify platform-local OS signatures before the candidate leaves this machine",
      ),
    );
    expect(
      index(
        "Verify platform-local OS signatures before the candidate leaves this machine",
      ),
    ).toBeLessThan(index("Remove the temporary keychain"));
    expect(steps[index("Remove the temporary keychain")].if).toContain(
      "always()",
    );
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

  it("refuses a macOS-only channel as a Pages deployment", async () => {
    await writeFile(
      join(fixture, "dist/native-channel.json"),
      JSON.stringify({
        version: "1.0.4",
        platforms: {
          "darwin-aarch64": { url: "https://x/a", signature: "s" },
        },
      }),
    );
    await expect(assemble(fixture)).rejects.toThrow("five-target");
  });
});
