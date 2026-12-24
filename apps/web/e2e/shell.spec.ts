import { expect, test, type Page } from "@playwright/test";

/** The bar across the top has room for all of it; the bar on a phone, for five. */
const SIDEBAR = ["Home", "Files", "Photos", "Search", "Shared links", "Trash", "Settings"];
const BAR = ["Home", "Files", "Photos", "Search", "More"];

function isPhone(page: Page) {
  return (page.viewportSize()?.width ?? 1280) < 768;
}

test.describe("application shell", () => {
  test("is fully operable with the keyboard", async ({ page }) => {
    await page.goto("/");

    // First stop is the skip link, then each destination in order.
    await page.keyboard.press("Tab");
    await expect(page.getByRole("link", { name: "Skip to content" })).toBeFocused();

    const destinations = isPhone(page) ? BAR : SIDEBAR;
    for (const destination of destinations) {
      await page.keyboard.press("Tab");
      await expect(page.getByRole("link", { name: destination, exact: true })).toBeFocused();
    }

    // The focused link navigates and the destination becomes current.
    await page.keyboard.press("Enter");
    const last = destinations.at(-1) ?? "";
    await expect(page).toHaveURL(new RegExp(`/${last.toLowerCase()}$`));
    await expect(page.getByRole("link", { name: last, exact: true })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  test("shows a visible focus ring on the focused destination", async ({ page }) => {
    await page.goto("/");

    const files = page.getByRole("link", { name: "Files", exact: true });
    await files.focus();

    const outlineWidth = await files.evaluate(
      (element) => getComputedStyle(element).outlineWidth,
    );

    expect(Number.parseFloat(outlineWidth)).toBeGreaterThan(0);
  });

  test("never covers page content with the navigation", async ({ page }) => {
    await page.goto("/");

    const nav = page.getByRole("navigation", { name: "Primary" });
    // The content wrapper, not `main`: `main` deliberately reserves
    // padding underneath the mobile bar, so its box extends behind it.
    const content = page.locator("main > div");

    await page.mouse.wheel(0, 2000);

    const navBox = await nav.boundingBox();
    const contentBox = await content.boundingBox();
    expect(navBox).not.toBeNull();
    expect(contentBox).not.toBeNull();

    const clearVertically = contentBox!.y + contentBox!.height <= navBox!.y + 1;
    // Wider screens have the bar along the top instead.
    const clearBelow = contentBox!.y >= navBox!.y + navBox!.height - 1;

    expect(clearVertically || clearBelow).toBe(true);
  });

  test("renders exactly one primary navigation, not a duplicate per breakpoint", async ({
    page,
  }) => {
    await page.goto("/");

    await expect(page.getByRole("navigation", { name: "Primary" })).toHaveCount(1);
    await expect(page.getByRole("link", { name: "Files", exact: true })).toHaveCount(1);
  });

  test("every section stays reachable when the server is unavailable", async ({ page }) => {
    for (const [path, destination] of [
      ["/", "Home"],
      ["/files", "Files"],
      ["/photos", "Photos"],
      ["/search", "Search"],
      isPhone(page) ? ["/more", "More"] : ["/settings", "Settings"],
      ["/trash", isPhone(page) ? "More" : "Trash"],
    ] as const) {
      await page.goto(path);

      // The shell is always usable: navigation never disappears because a
      // request failed.
      await expect(page.getByRole("link", { name: destination, exact: true })).toHaveAttribute(
        "aria-current",
        "page",
      );
      await expect(page.getByRole("main").getByRole("alert")).toBeVisible();
    }
  });
});
