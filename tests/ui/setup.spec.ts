import { expect, test } from "@playwright/test";

test("startup failure stays visible and actions fit narrow light and dark windows", async ({
  page,
}, testInfo) => {
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    await page.setViewportSize({ width: 380, height: 720 });
    await page.goto("/");
    await expect(
      page.getByRole("heading", { name: "DSH Desktop", exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("alert")).toContainText(
      "Cannot reach the desktop controller",
    );
    const start = page.getByRole("button", {
      name: "Start sandbox",
      exact: true,
    });
    await expect(start).toBeVisible();
    await start.focus();
    expect(
      await start.evaluate((node) => getComputedStyle(node).outlineStyle),
    ).not.toBe("none");
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth,
      ),
    ).toBe(true);
    await page.screenshot({
      path: testInfo.outputPath(`setup-${colorScheme}.png`),
      fullPage: true,
    });
  }
});

test("a failed native update stays visible after successful status polling", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let polls = 0;
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            document.documentElement.dataset.polls = String(++polls);
            return {
              phase: "ready",
              failure: null,
              update: "unconfigured",
              release: "test-release",
              background: false,
            };
          }
          throw { message: "Updates are not configured for this build." };
        },
      },
    });
  });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "Sandbox is running", exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Update desktop app", exact: true })
    .click();
  await page.waitForFunction(
    () => Number(document.documentElement.dataset.polls) >= 3,
  );
  await expect(page.getByRole("alert")).toContainText(
    "Updates are not configured for this build.",
  );
});

test("network policy edits send structured data and render labels as text", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const saved: unknown[] = [];
    Object.defineProperty(window, "__TAURI_PAYLOADS__", {
      value: saved,
    });
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string, args?: Record<string, unknown>) => {
          if (command === "status") {
            return {
              phase: "ready",
              failure: null,
              update: "unconfigured",
              release: "test-release",
              background: false,
              restart_required: false,
            };
          }
          if (command === "get_network_policy") {
            return {
              protected: ["10.0.0.0/8,blackhole", "192.168.0.0/16,blackhole"],
              additionalBlocks: [],
              allowedHosts: [],
            };
          }
          if (command === "set_network_policy") {
            saved.push(args);
            return null;
          }
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.setViewportSize({ width: 380, height: 900 });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "Network isolation" }),
  ).toBeVisible();
  await expect(page.getByText("10.0.0.0/8").first()).toBeVisible();
  await expect(page.getByText("Protected").first()).toBeVisible();
  await expect(
    page.getByText(/every process and agent command/i),
  ).toBeVisible();

  await page.locator("#block-input").fill("172.20.0.0/16");
  await page.getByRole("button", { name: "Add blocked range" }).click();
  await expect(page.getByText("172.20.0.0/16")).toBeVisible();

  await page.getByPlaceholder("192.168.1.50").fill("192.168.1.50");
  await page
    .getByPlaceholder("Label (optional)")
    .fill("<img src=x onerror=alert(1)>");
  await page.getByRole("button", { name: "Add allowed host" }).click();
  // The label must render as inert text, never markup.
  await expect(page.locator("#hosts-list img")).toHaveCount(0);
  await expect(
    page.getByText("<img src=x onerror=alert(1)>", { exact: true }),
  ).toBeVisible();

  await page.getByRole("button", { name: "Save network policy" }).click();
  await page.waitForFunction(
    () =>
      (window as unknown as { __TAURI_PAYLOADS__: unknown[] })
        .__TAURI_PAYLOADS__.length === 1,
  );
  const payload = await page.evaluate(
    () =>
      (window as unknown as { __TAURI_PAYLOADS__: unknown[] })
        .__TAURI_PAYLOADS__[0],
  );
  expect(payload).toEqual({
    policy: {
      additionalBlocks: ["172.20.0.0/16"],
      allowedHosts: [
        {
          address: "192.168.1.50",
          label: "<img src=x onerror=alert(1)>",
        },
      ],
    },
  });

  // Hostname-shaped blocks never enter the editable list.
  await page.locator("#block-input").fill("printer.local/32");
  await page.getByRole("button", { name: "Add blocked range" }).click();
  expect(await page.locator("#blocks-list li").count()).toBe(1);
  expect(
    await page
      .getByRole("button", { name: "Save network policy" })
      .isDisabled(),
  ).toBe(false);

  await page.getByRole("button", { name: "Reset to secure defaults" }).click();
  await expect(page.locator("#blocks-list li")).toHaveCount(0);
  await expect(page.locator("#hosts-list li")).toHaveCount(0);
});
