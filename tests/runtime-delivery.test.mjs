import { expect, it } from "vitest";
import { validateDelivery } from "../scripts/runtime-delivery.mjs";

it("runtime preparation rejects unsafe executables and incomplete platform delivery", () => {
  const artifact = {
    url: "https://example.invalid/tools.tar",
    sha256: "1".repeat(64),
    filename: "tools.tar",
  };
  const runtime = {
    tools: artifact,
    machine: { ...artifact, filename: "machine.raw.zst" },
  };
  validateDelivery(runtime, "darwin");
  expect(() => validateDelivery({ tools: artifact }, "darwin")).toThrow(
    "machine image",
  );
  for (const replacement of [
    { url: "http://example.invalid/tools.tar" },
    { url: "https://user:secret@example.invalid/tools.tar" },
    { filename: "../tools.tar" },
    { sha256: "unchecked" },
    { command: "shell" },
  ])
    expect(() =>
      validateDelivery(
        { ...runtime, tools: { ...artifact, ...replacement } },
        "darwin",
      ),
    ).toThrow("trusted HTTPS");
});
