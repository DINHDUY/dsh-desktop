import { expect, type Page, test } from "@playwright/test";

/**
 * The Settings tab sections are collapsible: open one before touching it.
 * Sections are addressed by their summary id; a click is idempotent-safe
 * because each helper asserts the state change it expects.
 */
async function openSettingsSection(page: Page, id: string) {
  await page.locator(`#${id} > summary`).click();
  await expect(page.locator(`#${id}`)).toHaveAttribute("open", "");
}

test("unsupported host-folder sharing is explained and existing mappings can be cleared", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let mappedPath: string | null = "/tmp/example/data";
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "failed",
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          if (command === "get_data_mount")
            return {
              path: mappedPath,
              applied_path: mappedPath,
              supported: false,
            };
          if (command === "set_data_mount") {
            mappedPath = null;
            return;
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");

  await expect(page.locator("#data-mount-intro")).toContainText(
    "Host-folder sharing is unavailable on macOS and Windows",
  );
  await expect(
    page.getByRole("textbox", { name: "Local folder for /data" }),
  ).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Mount /data", exact: true }),
  ).toBeDisabled();
  const clear = page.getByRole("button", { name: "Unmount /data" });
  await expect(clear).toBeVisible();
  await clear.click();
  await expect(page.locator("#mount-current")).toContainText(
    "Host-folder sharing is unavailable",
  );
  await expect(clear).toBeDisabled();
});

test("host-folder mapping controls remain available when the runtime supports sharing", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let mappedPath: string | null = "/tmp/previous-data";
    let appliedPath: string | null = mappedPath;
    let restartRequired = false;
    let phase = "ready";
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (
          command: string,
          args?: { input?: { path: string | null } },
        ) => {
          if (command === "status") {
            return {
              phase,
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: restartRequired,
              steps: [],
            };
          }
          if (command === "get_data_mount")
            return {
              path: mappedPath,
              applied_path: appliedPath,
              supported: true,
            };
          if (command === "plugin:dialog|open") return "/tmp/new-data";
          if (command === "set_data_mount") {
            mappedPath = args?.input?.path ?? null;
            restartRequired = true;
            return;
          }
          if (command === "restart") {
            appliedPath = mappedPath;
            restartRequired = false;
            phase = "ready";
            return;
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");

  await expect(page.locator("#data-mount-intro")).toContainText(
    "Optionally share a local folder",
  );
  await expect(page.locator("#data-mount-intro")).toContainText(
    "Folder changes require a restart if the sandbox is running",
  );
  const input = page.getByRole("textbox", { name: "Local folder for /data" });
  await expect(input).toBeVisible();
  await expect(input).toHaveValue("/tmp/previous-data");
  const table = page.getByRole("table", { name: "Host folder mappings" });
  await expect(table.getByRole("row")).toHaveCount(2);
  await expect(table.getByRole("row").nth(1)).toContainText("/data");
  await expect(table.getByRole("row").nth(1)).toContainText("Active");
  const choose = page.getByRole("button", { name: "Choose folder for /data" });
  const mount = page.getByRole("button", { name: "Mount /data", exact: true });
  const unmount = page.getByRole("button", { name: "Unmount /data" });
  for (const button of [choose, mount, unmount])
    await expect(button).toHaveAttribute(
      "title",
      (await button.getAttribute("aria-label")) ?? "",
    );
  await choose.click();
  await expect(input).toHaveValue("/tmp/new-data");
  await mount.click();
  await expect(table.getByRole("row")).toHaveCount(2);
  await expect(input).toHaveValue("/tmp/new-data");
  await expect(table.getByRole("row").nth(1)).toContainText(
    "Saved — restart required",
  );
  await expect(table.getByRole("row").nth(1)).toContainText(
    "Currently: /tmp/previous-data",
  );
  await expect(page.locator("#mount-current")).toContainText(
    "Folder changes saved. Restart the sandbox to apply them.",
  );
  const restart = page.getByRole("button", {
    name: "Restart now to apply",
    exact: true,
  });
  await expect(restart).toBeVisible();
  await expect(page.locator("#mount-restart-row")).toHaveAttribute(
    "data-pending",
    "true",
  );
  await restart.click();
  await expect(restart).toBeHidden();
  await expect(page.locator("#mount-restart-row")).toHaveAttribute(
    "data-pending",
    "false",
  );
  await expect(table.getByRole("row")).toHaveCount(2);
  await expect(table.getByRole("row").nth(1)).toContainText("Active");
  await unmount.click();
  await expect(table.getByRole("row").nth(1)).toContainText(
    "Currently: /tmp/new-data",
  );
  await expect(page.locator("#mount-current")).toHaveText(
    "Removal is saved. Restart the sandbox to unmount the active folder.",
  );
  await restart.click();
  await expect(input).toHaveValue("");
  await expect(table.getByRole("row").nth(1)).toContainText("Not mapped");
  await expect(page.locator("#mount-current")).toHaveText(
    "No host folder is mounted at /data.",
  );
});

test("saved mapping is not presented as active when the sandbox is not ready", async ({
  page,
}) => {
  await page.setViewportSize({ width: 380, height: 720 });
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status")
            return {
              phase: "failed",
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          if (command === "get_data_mount")
            return {
              path: "/tmp/saved-data",
              applied_path: "/tmp/saved-data",
              supported: true,
            };
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");
  const table = page.getByRole("table", { name: "Host folder mappings" });
  await expect(table.getByRole("row").nth(1)).toContainText("Saved");
  await expect(
    page.getByRole("textbox", { name: "Local folder for /data" }),
  ).toHaveValue("/tmp/saved-data");
  await expect(page.locator("#mount-current")).toHaveText(
    "The sandbox is not ready; the current mount cannot be confirmed.",
  );
  await expect(page.locator("#mount-restart")).toBeHidden();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
});

test("folder changes saved while stopped apply at the next start", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let phase = "ready";
    let mounts: { name: string; path: string }[] = [];
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (
          command: string,
          args?: { input?: { name: string; path: string } },
        ) => {
          if (command === "status")
            return {
              phase,
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: mounts.length > 0,
              steps: [],
            };
          if (command === "stop") {
            phase = "idle";
            return;
          }
          if (command === "get_data_mount")
            return {
              path: null,
              applied_path: null,
              supported: true,
              named_mounts: mounts,
              applied_named_mounts: [],
            };
          if (command === "set_data_mount" && args?.input) {
            mounts = [args.input];
            return;
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Stop sandbox" }).click();
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");
  await page.getByRole("textbox", { name: "New mount name" }).fill("projects");
  await page
    .getByRole("textbox", { name: "Local folder for new mount" })
    .fill("/projects");
  await page.getByRole("button", { name: "Mount new folder" }).click();
  await expect(page.locator("#mount-current")).toHaveText(
    "The sandbox is stopped. Saved mappings apply when it starts.",
  );
  await expect(page.locator("#mount-restart")).toBeHidden();
  await expect(page.locator("#mount-restart-row")).toHaveAttribute(
    "data-pending",
    "false",
  );
  await expect(
    page
      .getByRole("table", { name: "Host folder mappings" })
      .getByRole("row")
      .filter({ hasText: "/mnt/projects" }),
  ).toContainText("Saved");
});

test("host-folder settings report load failures and retry when reopened", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let attempts = 0;
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status")
            return {
              phase: "failed",
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          if (command === "get_data_mount") {
            attempts += 1;
            if (attempts === 1) throw { message: "Controller unavailable" };
            return { path: "/tmp/data", applied_path: null, supported: true };
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await expect(page.locator("#mount-current")).toHaveText(
    "Could not load host-folder settings. Close and reopen this section to retry.",
  );
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");
  await expect(
    page
      .getByRole("table", { name: "Host folder mappings" })
      .getByRole("row")
      .nth(1),
  ).toContainText("Saved");
});

test("mount drafts survive refresh and picker cancellation or failure", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let dialogAttempts = 0;
    const state = { phase: "ready" };
    window.addEventListener("test-mount-fail", () => {
      state.phase = "failed";
    });
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: state.phase,
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          if (command === "get_data_mount")
            return {
              path: "/original",
              applied_path: "/original",
              supported: true,
              named_mounts: [],
              applied_named_mounts: [],
            };
          if (command === "plugin:dialog|open") {
            dialogAttempts++;
            if (dialogAttempts === 1) return null;
            throw { message: "Picker unavailable" };
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");
  const input = page.getByRole("textbox", { name: "Local folder for /data" });
  await input.fill("/draft");
  const row = page
    .getByRole("table", { name: "Host folder mappings" })
    .getByRole("row")
    .nth(1);
  await expect(row).toContainText("Unsaved edit");
  await expect(row).toContainText("Saved: /original");
  await expect(row).toContainText("Currently: /original");
  await page.getByRole("button", { name: "Choose folder for /data" }).click();
  await expect(input).toHaveValue("/draft");
  await page.getByRole("button", { name: "Choose folder for /data" }).click();
  await expect(page.locator("#mount-error")).toContainText(
    "could not be opened",
  );
  await expect(input).toHaveValue("/draft");
  await input.focus();
  await page.evaluate(() => window.dispatchEvent(new Event("test-mount-fail")));
  await expect(row).toContainText("Unsaved edit");
  await expect(row).not.toContainText("Currently:");
  await expect(input).toHaveValue("/draft");
  await expect(input).toBeFocused();
});

test("multiple named folders can be added, applied, replaced and removed", async ({
  page,
}) => {
  await page.setViewportSize({ width: 380, height: 720 });
  await page.addInitScript(() => {
    let mounts: { name: string; path: string }[] = [];
    let applied: { name: string; path: string }[] = [];
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (
          command: string,
          args?: { input?: { name?: string; path: string | null } },
        ) => {
          if (command === "status")
            return {
              phase: "ready",
              failure: null,
              update: "",
              release: null,
              background: false,
              restart_required:
                JSON.stringify(mounts) !== JSON.stringify(applied),
              steps: [],
            };
          if (command === "get_data_mount")
            return {
              path: "/legacy",
              applied_path: "/legacy",
              supported: true,
              named_mounts: mounts.map((item) => ({ ...item })),
              applied_named_mounts: applied.map((item) => ({ ...item })),
            };
          if (command === "set_data_mount" && args?.input?.name) {
            const { name, path } = args.input;
            if (path === "/invalid")
              throw { message: "Folder cannot be shared." };
            mounts = mounts.filter((mount) => mount.name !== name);
            if (path) mounts.push({ name, path });
            mounts.sort((a, b) => a.name.localeCompare(b.name));
            return;
          }
          if (command === "restart") {
            applied = mounts.map((item) => ({ ...item }));
            return;
          }
          if (command === "take_logs") return [];
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "mount-section");
  const name = page.getByRole("textbox", { name: "New mount name" });
  const path = page.getByRole("textbox", {
    name: "Local folder for new mount",
  });
  const add = page.getByRole("button", { name: "Mount new folder" });
  const table = page.getByRole("table", { name: "Host folder mappings" });
  await expect(table.getByRole("columnheader")).toHaveText([
    "Container path",
    "Local folder",
    "Status",
    "Mount",
    "Unmount",
  ]);
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
  await name.fill("../bad");
  await path.fill("/projects");
  await add.click();
  await expect(page.locator("#mount-error")).toContainText(
    "starting with a letter or number",
  );
  await name.fill("projects");
  await path.fill("/invalid");
  await add.click();
  await expect(page.locator("#mount-error")).toHaveText(
    "Folder cannot be shared.",
  );
  await expect(page.locator("#mount-restart")).toBeHidden();
  await expect(page.locator("#mount-restart-row")).toHaveAttribute(
    "data-pending",
    "false",
  );
  await path.fill("/projects");
  await add.click();
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/projects" }),
  ).toContainText("Saved — restart required");
  await expect(page.locator("#mount-current")).toHaveText(
    "Folder changes saved. Restart the sandbox to apply them.",
  );
  await expect(page.locator("#mount-restart-row")).toHaveAttribute(
    "data-pending",
    "true",
  );
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= window.innerWidth,
    ),
  ).toBe(true);
  await expect(
    page.getByRole("button", { name: "Mount /mnt/projects", exact: true }),
  ).toHaveAttribute("title", "Mount /mnt/projects");
  await expect(
    page.getByRole("button", { name: "Unmount /mnt/projects" }),
  ).toHaveAttribute("title", "Unmount /mnt/projects");
  await name.fill("archive");
  await path.fill("/archive");
  await add.click();
  await expect(table.getByRole("row")).toHaveCount(5);
  const restart = page.getByRole("button", { name: "Restart now to apply" });
  await restart.click();
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/projects" }),
  ).toContainText("Active");
  await expect(
    page.getByRole("textbox", { name: "Local folder for /data" }),
  ).toHaveValue("/legacy");
  await name.fill("projects");
  await add.click();
  await expect(page.locator("#mount-error")).toContainText("already exists");
  await name.fill("");
  const projectsInput = page.getByRole("textbox", {
    name: "Local folder for /mnt/projects",
  });
  await projectsInput.fill("/replacement");
  await page
    .getByRole("button", { name: "Mount /mnt/projects", exact: true })
    .click();
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/projects" }),
  ).toHaveCount(1);
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/projects" }),
  ).toContainText("Currently: /projects");
  await page.getByRole("button", { name: "Unmount /mnt/archive" }).click();
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/archive" }),
  ).toContainText("removal pending");
  await restart.click();
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/archive" }),
  ).toHaveCount(0);
  await expect(projectsInput).toHaveValue("/replacement");
  await expect(
    table.getByRole("row").filter({ hasText: "/mnt/projects" }),
  ).toContainText("Active");
});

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
    // The composed card action plus the valid lifecycle retry stay visible.
    await expect(start).toBeVisible();
    await start.focus();
    expect(
      await page.evaluate(
        () =>
          getComputedStyle(document.activeElement as HTMLElement).outlineStyle,
      ),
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

test("the opening state shows no lifecycle controls before the first status", async ({
  page,
}) => {
  await page.addInitScript(() => {
    let release: (() => void) | undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    Object.defineProperty(window, "__TAURI_RELEASE_STATUS__", {
      value: () => release?.(),
    });
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") await gate;
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "Opening DSH Desktop…" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start sandbox", exact: true }),
  ).toBeHidden();
  await expect(
    page.getByRole("button", { name: "Cancel startup", exact: true }),
  ).toBeHidden();
});

test("a ready sandbox matches its headline, icon and single primary action", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "ready",
              failure: null,
              update: "unconfigured",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "Sandbox is running", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText("Your sessions are available and protected."),
  ).toBeVisible();
  // A command that completed leaves no progress bar or waiting steps.
  await expect(page.getByRole("progressbar")).toBeHidden();
  // Stop stays a quiet secondary action.
  await expect(
    page.getByRole("button", { name: "Stop sandbox", exact: true }),
  ).toBeAttached();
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
  // Update controls live under the collapsed Updates disclosure.
  await page.locator("#updates-disclosure").evaluate((node) => {
    (node as HTMLDetailsElement).open = true;
  });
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
  // The network policy lives on the Settings tab, in collapsible sections.
  await page.getByRole("tab", { name: "Settings" }).click();
  await openSettingsSection(page, "policy-section");
  await openSettingsSection(page, "protected-disclosure");
  await expect(page.getByText("10.0.0.0/8").first()).toBeVisible();
  await expect(page.getByText("Protected").first()).toBeVisible();

  // Extra blocked ranges start collapsed and reveal their table on expand.
  await expect(page.locator("#blocks-disclosure table")).toBeHidden();
  await openSettingsSection(page, "blocks-disclosure");
  await expect(page.locator("#blocks-disclosure table")).toBeVisible();
  await openSettingsSection(page, "hosts-disclosure");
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
  // The entry renders as table cells: address, exact ports and the label.
  const hostRow = page.locator("#hosts-list tr").first();
  await expect(hostRow.getByRole("cell").nth(0)).toHaveText("192.168.1.50");
  await expect(hostRow.getByRole("cell").nth(1)).toHaveText("TCP");
  await expect(hostRow.getByRole("cell").nth(2)).toHaveText("443, 8443");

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
  expect(await page.locator("#blocks-list tr").count()).toBe(1);
  expect(
    await page
      .getByRole("button", { name: "Save network policy" })
      .isDisabled(),
  ).toBe(false);

  // Missing ports are refused: an allowed address is not all-ports access.
  await page.getByPlaceholder("192.168.1.50").fill("192.168.1.51");
  await page.getByRole("button", { name: "Add allowed service" }).click();
  expect(await page.locator("#hosts-list tr").count()).toBe(1);
  await expect(page.getByRole("alert")).toContainText(/explicit ports/i);

  await page.getByRole("button", { name: "Reset to secure defaults" }).click();
  await expect(page.locator("#blocks-list tr")).toHaveCount(0);
  await expect(page.locator("#hosts-list tr")).toHaveCount(0);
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
  await openSettingsSection(page, "policy-section");
  await openSettingsSection(page, "hosts-disclosure");

  // The private list still refuses Tailscale space with inline feedback.
  await page.getByPlaceholder("192.168.1.50").fill("100.68.97.86");
  await page.locator("#host-ports").fill("443");
  await page.getByRole("button", { name: "Add allowed service" }).click();
  await expect(page.locator("#hosts-list tr")).toHaveCount(0);
  await expect(page.locator("#policy-error")).toBeVisible();

  // The shared list is its own collapsible section.
  await openSettingsSection(page, "cgnat-disclosure");

  // The UDP protocol is selectable on the shared channel.
  await page.getByPlaceholder("100.68.97.86").fill("100.68.97.86");
  await page.selectOption("#cgnat-protocol", "UDP");
  await page.locator("#cgnat-ports").fill("41641");
  await page.locator("#cgnat-label-input").fill("<img src=x onerror=alert(1)>");
  await page.getByRole("button", { name: "Add shared endpoint" }).click();
  await expect(page.locator("#cgnat-list img")).toHaveCount(0);
  await expect(page.locator("#cgnat-list tr")).toHaveCount(1);
  await expect(page.locator("#policy-error")).toBeHidden();

  // A non-CGNAT address is refused by the shared channel.
  await page.getByPlaceholder("100.68.97.86").fill("192.168.1.50");
  await page.locator("#cgnat-ports").fill("443");
  await page.getByRole("button", { name: "Add shared endpoint" }).click();
  await expect(page.locator("#cgnat-list tr")).toHaveCount(1);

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
  // The pending section lives inside the collapsible network policy and
  // surfaces only when migrated entries exist.
  await openSettingsSection(page, "policy-section");
  await expect(page.locator("#pending-disclosure > summary")).toBeVisible();
  await expect(page.locator("#pending-disclosure table")).toBeHidden();
  await openSettingsSection(page, "pending-disclosure");
  await expect(page.locator("#pending-list tr")).toHaveCount(2);
  // Public entries are flagged unnecessary in the status column; private
  // ones simply stay idle.
  const publicRow = page.locator("#pending-list tr").first();
  await expect(publicRow.getByRole("cell").nth(0)).toHaveText("8.8.8.8");
  await expect(publicRow.getByRole("cell").nth(1)).toContainText(/Public/i);
  await expect(
    page.locator("#pending-list tr").nth(1).getByRole("cell").nth(0),
  ).toHaveText("192.168.1.50");
  // Unnecessary public entries offer no conversion; private entries offer an
  // explicit Convert that only pre-fills the form, never activates directly.
  await expect(publicRow.locator("button")).toHaveCount(0);
  await expect(
    page.locator("#pending-list tr").nth(1).locator("button"),
  ).toHaveCount(1);
  // Nothing activates automatically: the endpoint lists stay empty and
  // saving only persists the (empty) endpoint fields.
  await expect(page.locator("#hosts-list tr")).toHaveCount(0);
  await expect(page.locator("#cgnat-list tr")).toHaveCount(0);
  await page.locator("#pending-list tr").nth(1).locator("button").click();
  // Convert suggests TCP 443 in the private-services form; the user still
  // confirms, so the collapsible section opens for the pre-filled fields.
  await openSettingsSection(page, "hosts-disclosure");
  await expect(page.locator("#hosts-disclosure table")).toBeVisible();
  await expect(page.locator("#host-input")).toHaveValue("192.168.1.50");
  await expect(page.locator("#host-protocol")).toHaveValue("TCP");
  await expect(page.locator("#host-ports")).toHaveValue("443");
  await expect(page.locator("#label-input")).toHaveValue("printer");
  await expect(page.locator("#hosts-list tr")).toHaveCount(0);
  await page.locator("#add-host").click();
  await expect(page.locator("#hosts-list tr")).toHaveCount(1);
  const promotedRow = page.locator("#hosts-list tr").first();
  await expect(promotedRow.getByRole("cell").nth(0)).toHaveText("192.168.1.50");
  await expect(promotedRow.getByRole("cell").nth(1)).toHaveText("TCP");
  await expect(promotedRow.getByRole("cell").nth(2)).toHaveText("443");
});

const ACTIVE_STEPS = [
  { id: "podman", state: "done" },
  { id: "images", state: "running" },
  { id: "policy", state: "pending" },
  { id: "session", state: "pending" },
  { id: "containers", state: "pending" },
  { id: "isolation", state: "pending" },
  { id: "health", state: "pending" },
  { id: "ready", state: "pending" },
] as const;

function startingStatus() {
  return {
    phase: "provisioning",
    failure: null,
    update: "",
    release: "1.0.3",
    background: false,
    restart_required: false,
    steps: ACTIVE_STEPS,
  };
}

test("startup progress speaks to the user, not to system internals", async ({
  page,
}) => {
  await page.addInitScript((status) => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") return status;
          throw { message: "Unexpected command." };
        },
      },
    });
  }, startingStatus());
  await page.setViewportSize({ width: 760, height: 660 });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "Getting your workspace ready" }),
  ).toBeVisible();
  // Current activity and step count are plain language, inside the status card.
  await expect(
    page.getByText("Verifying required app files", { exact: true }),
  ).toBeVisible();
  await expect(page.getByText("Step 2 of 8")).toBeVisible();
  await expect(page.getByRole("progressbar")).toBeVisible();
  // The eight technical rows live under the collapsed Startup details.
  await expect(page.locator("#steps li")).toHaveCount(8);
  const details = page.locator("#startup-details");
  await expect(details).not.toHaveAttribute("open", "");
  // Updates and raw logs never compete with the startup task by default.
  await expect(page.locator("#updates-disclosure")).not.toHaveAttribute(
    "open",
    "",
  );
  await expect(page.locator("#technical-details")).not.toHaveAttribute(
    "open",
    "",
  );
  // Startup fits the default window without scrolling.
  expect(
    await page.evaluate(
      () => document.documentElement.scrollHeight <= window.innerHeight,
    ),
  ).toBe(true);
});

test("a recoverable failure composes cause, safety and one action", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "failed",
              failure: {
                code: "authorization_required",
                message: "Runtime installer handed to the operating system.",
              },
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [
                { id: "podman", state: "failed" },
                { id: "images", state: "pending" },
                { id: "policy", state: "pending" },
                { id: "session", state: "pending" },
                { id: "containers", state: "pending" },
                { id: "isolation", state: "pending" },
                { id: "health", state: "pending" },
                { id: "ready", state: "pending" },
              ],
            };
          }
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.goto("/");
  // Headline is the user task, and the card carries error semantics.
  await expect(
    page.getByRole("heading", { name: "Finish installing Podman" }),
  ).toBeVisible();
  await expect(page.locator("#status-card")).toHaveAttribute(
    "data-state",
    "error",
  );
  // One sentence of reassurance about session safety is present.
  await expect(page.locator("#supporting")).toContainText(
    "Your sessions and settings are safe.",
  );
  // The recovery action leads; the neutral lifecycle retry stays available.
  await expect(
    page.getByRole("button", { name: "Continue installation", exact: true }),
  ).toBeVisible();
  expect(
    await page
      .getByRole("button", { name: "Continue installation", exact: true })
      .evaluate((node) => node.classList.contains("primary")),
  ).toBe(true);
  // What happened exposes the technical message and failed step.
  await expect(page.locator("#what-happened")).toHaveAttribute("open", "");
  await expect(page.locator("#failure-message")).toContainText(
    "Runtime installer handed to the operating system.",
  );
  await expect(page.locator("#failure-message")).toContainText(
    "Checking the Podman runtime",
  );
  // Raw logs stay one level deeper and are not auto-exposed.
  await expect(page.locator("#technical-details")).not.toHaveAttribute(
    "open",
    "",
  );
});

test("an unknown failure offers retry and keeps session reassurance", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "failed",
              failure: {
                code: "ownership_conflict",
                message: "Volume is owned elsewhere.",
              },
              update: "",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "We couldn’t start DSH Desktop" }),
  ).toBeVisible();
  await expect(page.locator("#supporting")).toContainText(
    "Your sessions were not deleted. Review details or try again.",
  );
  await expect(
    page.getByText(
      "Your sessions and settings are stored separately and were not touched.",
    ),
  ).toBeVisible();
  // Start stays the only lifecycle action; no recovery action is offered.
  await expect(
    page.getByRole("button", { name: "Start sandbox", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Continue installation" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Restart sandbox", exact: true }),
  ).toHaveCount(0);
});

test("raw logs replace their placeholder only when output arrives", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(globalThis, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "ready",
              failure: null,
              update: "unconfigured",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          if (command === "take_logs") {
            // The placeholder appears on the first poll; real output arrives
            // on later polls so the replacement can be observed.
            const scope = globalThis as { __logPolls?: number };
            scope.__logPolls = (scope.__logPolls ?? 0) + 1;
            if (scope.__logPolls < 2) return [];
            return [{ source: "compose", line: "harness container started" }];
          }
          throw { message: `Unexpected command ${command}.` };
        },
      },
    });
  });
  await page.goto("/");
  await page.locator("#technical-details").evaluate((node) => {
    (node as HTMLDetailsElement).open = true;
  });
  const list = page.locator("#log-list");
  await expect(list).toContainText("No container output yet.");
  await expect(list).toContainText("harness container started");
  // The placeholder never coexists with real log lines.
  await expect(list).not.toContainText("No container output yet.");
  // The pause toggle starts with complete semantics.
  await expect(
    page.getByRole("button", { name: "Pause live updates" }),
  ).toHaveAttribute("aria-pressed", "false");
});

test("tabs follow the conventional keyboard pattern", async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (command: string) => {
          if (command === "status") {
            return {
              phase: "ready",
              failure: null,
              update: "unconfigured",
              release: null,
              background: false,
              restart_required: false,
              steps: [],
            };
          }
          throw { message: "Unexpected command." };
        },
      },
    });
  });
  await page.goto("/");
  const settings = page.getByRole("tab", { name: "Settings" });
  const sandbox = page.getByRole("tab", { name: "Sandbox" });
  await expect(settings).toHaveAttribute("aria-controls", "panel-settings");
  await expect(sandbox).toHaveAttribute("aria-controls", "panel-sandbox");
  // Only the selected tab is in the tab sequence.
  await expect(sandbox).toHaveAttribute("tabindex", "0");
  await expect(settings).toHaveAttribute("tabindex", "-1");
  await settings.focus();
  await page.keyboard.press("ArrowRight");
  // Two tabs: wrapping right returns to the first.
  await expect(sandbox).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(settings).toBeFocused();
  await expect(settings).toHaveAttribute("aria-selected", "true");
});
