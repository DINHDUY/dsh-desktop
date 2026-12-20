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
              restart_required: false,
              steps: [],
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
              steps: [],
            };
          }
          if (command === "get_network_policy") {
            return {
              protected: ["10.0.0.0/8,blackhole", "192.168.0.0/16,blackhole"],
              additionalBlocks: [],
              allowedEndpoints: [],
              cgnatEndpoints: [],
              pendingExceptions: [],
              migratedFromIpOnly: false,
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
  // The network policy lives on the Settings tab.
  await page.getByRole("tab", { name: "Settings" }).click();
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

  // An allowed service is an address + protocol + exact ports triple.
  await page.getByPlaceholder("192.168.1.50").fill("192.168.1.50");
  await page.locator("#host-ports").fill("443, 8443");
  await page.locator("#label-input").fill("<img src=x onerror=alert(1)>");
  await page.getByRole("button", { name: "Add allowed service" }).click();
  // The label must render as inert text, never markup.
  await expect(page.locator("#hosts-list img")).toHaveCount(0);
  await expect(
    page.getByText("<img src=x onerror=alert(1)>", { exact: true }),
  ).toBeVisible();
  // The entry shows address, protocol and every exact port.
  await expect(page.locator("#hosts-list li").first()).toContainText(
    "192.168.1.50 · TCP 443, 8443",
  );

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
      allowedEndpoints: [
        {
          address: "192.168.1.50",
          protocol: "TCP",
          ports: [443, 8443],
          label: "<img src=x onerror=alert(1)>",
        },
      ],
      cgnatEndpoints: [],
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

  // Missing ports are refused: an allowed address is not all-ports access.
  await page.getByPlaceholder("192.168.1.50").fill("192.168.1.51");
  await page.getByRole("button", { name: "Add allowed service" }).click();
  expect(await page.locator("#hosts-list li").count()).toBe(1);
  await expect(page.getByRole("alert")).toContainText(/explicit ports/i);

  await page.getByRole("button", { name: "Reset to secure defaults" }).click();
  await expect(page.locator("#blocks-list li")).toHaveCount(0);
  await expect(page.locator("#hosts-list li")).toHaveCount(0);
});

test("a Tailscale service enters the bounded shared list, not the private one", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const saved: unknown[] = [];
    Object.defineProperty(window, "__TAURI_PAYLOADS__", { value: saved });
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
              steps: [],
            };
          }
          if (command === "get_network_policy") {
            return {
              protected: ["100.64.0.0/10,blackhole"],
              additionalBlocks: [],
              allowedEndpoints: [],
              cgnatEndpoints: [],
              pendingExceptions: [],
              migratedFromIpOnly: false,
            };
          }
          if (command === "set_network_policy") {
            saved.push(args);
            return null;
          }
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await expect(
    page.getByRole("heading", { name: "Network isolation" }),
  ).toBeVisible();

  // The private list still refuses Tailscale space with inline feedback.
  await page.getByPlaceholder("192.168.1.50").fill("100.68.97.86");
  await page.locator("#host-ports").fill("443");
  await page.getByRole("button", { name: "Add allowed service" }).click();
  await expect(page.locator("#hosts-list li")).toHaveCount(0);
  await expect(page.locator("#policy-error")).toBeVisible();

  // The UDP protocol is selectable on the shared channel.
  await page.getByPlaceholder("100.68.97.86").fill("100.68.97.86");
  await page.selectOption("#cgnat-protocol", "UDP");
  await page.locator("#cgnat-ports").fill("41641");
  await page.locator("#cgnat-label-input").fill("<img src=x onerror=alert(1)>");
  await page.getByRole("button", { name: "Add shared endpoint" }).click();
  await expect(page.locator("#cgnat-list img")).toHaveCount(0);
  await expect(page.locator("#cgnat-list li")).toHaveCount(1);
  await expect(page.locator("#policy-error")).toBeHidden();

  // A non-CGNAT address is refused by the shared channel.
  await page.getByPlaceholder("100.68.97.86").fill("192.168.1.50");
  await page.locator("#cgnat-ports").fill("443");
  await page.getByRole("button", { name: "Add shared endpoint" }).click();
  await expect(page.locator("#cgnat-list li")).toHaveCount(1);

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
      additionalBlocks: [],
      allowedEndpoints: [],
      cgnatEndpoints: [
        {
          address: "100.68.97.86",
          protocol: "UDP",
          ports: [41641],
          label: "<img src=x onerror=alert(1)>",
        },
      ],
    },
  });
});

test("legacy IP-only exceptions render pending and never activate", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "idle",
              failure: null,
              update: "unconfigured",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          if (command === "get_network_policy") {
            return {
              protected: ["100.64.0.0/10,blackhole"],
              additionalBlocks: [],
              allowedEndpoints: [],
              cgnatEndpoints: [],
              pendingExceptions: [
                { address: "8.8.8.8", label: "dns", unnecessary: true },
                {
                  address: "192.168.1.50",
                  label: "printer",
                  unnecessary: false,
                },
              ],
              migratedFromIpOnly: true,
            };
          }
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  // The pending section appears only with migrated entries.
  await expect(
    page.getByRole("heading", { name: "Pending migration" }),
  ).toBeVisible();
  await expect(page.locator("#pending-list li")).toHaveCount(2);
  // Public entries are flagged unnecessary; private ones simply stay idle.
  await expect(page.locator("#pending-list li").first()).toContainText(
    "8.8.8.8",
  );
  await expect(page.locator("#pending-list li").first()).toContainText(
    /Public/i,
  );
  await expect(page.locator("#pending-list li").nth(1)).toContainText(
    "192.168.1.50",
  );
  // Unnecessary public entries offer no conversion; private entries offer an
  // explicit Convert that only pre-fills the form, never activates directly.
  await expect(
    page.locator("#pending-list li").first().locator("button"),
  ).toHaveCount(0);
  await expect(
    page.locator("#pending-list li").nth(1).locator("button"),
  ).toHaveCount(1);
  // Nothing activates automatically: the endpoint lists stay empty and
  // saving only persists the (empty) endpoint fields.
  await expect(page.locator("#hosts-list li")).toHaveCount(0);
  await expect(page.locator("#cgnat-list li")).toHaveCount(0);
  await page.locator("#pending-list li").nth(1).locator("button").click();
  // Convert suggests TCP 443 in the endpoint form; the user still confirms.
  await expect(page.locator("#host-input")).toHaveValue("192.168.1.50");
  await expect(page.locator("#host-protocol")).toHaveValue("TCP");
  await expect(page.locator("#host-ports")).toHaveValue("443");
  await expect(page.locator("#label-input")).toHaveValue("printer");
  await expect(page.locator("#hosts-list li")).toHaveCount(0);
  await page.locator("#add-host").click();
  await expect(page.locator("#hosts-list li")).toHaveCount(1);
  await expect(page.locator("#hosts-list li").first()).toContainText(
    "192.168.1.50 · TCP 443",
  );
});
