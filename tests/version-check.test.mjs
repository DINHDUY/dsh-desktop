import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { expect, it } from "vitest";
import { checkVersions } from "../scripts/version-check.mjs";

async function scaffold(version = "1.0.1", overrides = {}) {
  const root = await mkdtemp(join(tmpdir(), "dsh-version-check-"));
  const files = {
    "package.json": JSON.stringify({ name: "app", version }),
    "Cargo.toml": `[workspace]\nmembers = ["crates/controller", "src-tauri"]\n\n[workspace.package]\nversion = "${version}"\nedition = "2024"\n`,
    "crates/controller/Cargo.toml": `[package]\nname = "sandbox-controller"\nversion.workspace = true\nedition.workspace = true\n`,
    "src-tauri/Cargo.toml": `[package]\nname = "sandbox-desktop"\nversion.workspace = true\nedition.workspace = true\n`,
    "src-tauri/tauri.conf.json": JSON.stringify({ version }),
    "Cargo.lock": `[[package]]\nname = "sandbox-controller"\nversion = "${version}"\n\n[[package]]\nname = "sandbox-desktop"\nversion = "${version}"\n`,
    ...overrides,
  };
  for (const [file, content] of Object.entries(files)) {
    await mkdir(join(root, dirname(file)), { recursive: true });
    await writeFile(join(root, file), content);
  }
  return root;
}

it("accepts a coherent fixture tree", async () => {
  const root = await scaffold("1.0.1");
  try {
    expect(checkVersions(root)).toBe("1.0.1");
    expect(checkVersions(root, "1.0.1")).toBe("1.0.1");
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("rejects mismatching manifest versions", async () => {
  const root = await scaffold("1.0.1", {
    "package.json": JSON.stringify({ name: "app", version: "1.0.2" }),
  });
  try {
    expect(() => checkVersions(root)).toThrow(
      /Version mismatch:.*package\.json=1\.0\.2/,
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("rejects mismatching Cargo.lock workspace entries", async () => {
  const root = await scaffold("1.0.1", {
    "Cargo.lock": `[[package]]\nname = "sandbox-controller"\nversion = "1.0.2"\n\n[[package]]\nname = "sandbox-desktop"\nversion = "1.0.1"\n`,
  });
  try {
    expect(() => checkVersions(root)).toThrow(
      /Cargo\.lock package sandbox-controller="1\.0\.2"/,
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("rejects non-SemVer versions", async () => {
  const root = await scaffold("1.0.1", {
    "package.json": JSON.stringify({ name: "app", version: "v1.0.1" }),
    "Cargo.toml": `[workspace]\nmembers = ["crates/controller", "src-tauri"]\n\n[workspace.package]\nversion = "1.0.1"\nedition = "2024"\n`,
    "src-tauri/tauri.conf.json": JSON.stringify({ version: "v1.0.1" }),
    "Cargo.lock": `[[package]]\nname = "sandbox-controller"\nversion = "1.0.1"\n\n[[package]]\nname = "sandbox-desktop"\nversion = "1.0.1"\n`,
  });
  try {
    expect(() => checkVersions(root)).toThrow(/package\.json.*strict SemVer/u);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("rejects workspace members that hardcode their version", async () => {
  const root = await scaffold("1.0.1", {
    "crates/controller/Cargo.toml": `[package]\nname = "sandbox-controller"\nversion = "1.0.1"\nedition = "2024"\n`,
  });
  try {
    expect(() => checkVersions(root)).toThrow(
      /crates\/controller\/Cargo\.toml does not declare version\.workspace = true/,
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

it("rejects an expected version mismatch", async () => {
  const root = await scaffold("1.0.1");
  try {
    expect(() => checkVersions(root, "2.0.0")).toThrow(
      /manifest version 1\.0\.1 does not match expected version 2\.0\.0/,
    );
    process.env.DSH_RELEASE_VERSION_NATIVE = "2.0.0";
    expect(() => checkVersions(root, "1.0.1")).toThrow(
      /DSH_RELEASE_VERSION_NATIVE 2\.0\.0/,
    );
  } finally {
    delete process.env.DSH_RELEASE_VERSION_NATIVE;
    await rm(root, { recursive: true, force: true });
  }
});
