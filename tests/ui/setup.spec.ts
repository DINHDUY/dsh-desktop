import { expect, test } from "@playwright/test";

test("startup failure stays visible and actions fit narrow light and dark windows", async ({
  page,
}, testInfo) => {
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    await page.setViewportSize({ width: 380, height: 720 });
    await page.goto("/");
    await expect(
      page.getByRole("heading", { name: "DeepSeek sandbox", exact: true }),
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
