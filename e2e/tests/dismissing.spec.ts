// US-11, US-12, run after every other test (see playwright.config.ts): a
// dismissed line stays away on the server for every device, and a confirmed
// backup ends the reminder, so either changes what the other tests see.
import { expect, type Locator, test } from "@playwright/test";
import { STATE_FILE } from "../server";

/** Whether the bell is greyed out, as it is with nothing due. */
const greyed = async (bell: Locator) =>
  bell.evaluate((element) => getComputedStyle(element).filter.includes("grayscale"));

test.describe.configure({ mode: "serial" });

// Every device alike, with sessions of their own, is the server's test; here
// a second browser window with the same login.
test("a dismissed line stays away, after a reload and in another window", async ({ page, browser }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  await expect(notifications.locator(".count")).toHaveText("1");
  expect(await greyed(notifications)).toBe(false);
  await notifications.click();
  const panel = page.locator("#things-to-do");

  await panel.getByRole("button", { name: "Ausblenden" }).click();

  // The last line gone, the panel closes by itself, and the bell is greyed.
  await expect(panel).toBeHidden();
  await expect(notifications).toHaveAttribute("aria-expanded", "false");
  await expect(notifications.locator(".count")).toHaveCount(0);
  await expect.poll(() => greyed(notifications)).toBe(true);

  await page.reload();
  await expect(page.locator("h1")).toHaveText("Übersicht");
  await expect(notifications.locator(".count")).toHaveCount(0);
  expect(await greyed(notifications)).toBe(true);

  const other = await browser.newContext({ storageState: STATE_FILE });
  const second = await other.newPage();
  await second.goto("/");
  await expect(second.locator("h1")).toHaveText("Übersicht");
  await second.getByRole("button", { name: "Zu erledigen" }).click();
  await expect(second.locator("#things-to-do")).toHaveText("Nichts zu erledigen.");
  await other.close();
});

test("the settings say when the API key was made and the last backup confirmed", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("button", { name: "Neuen API-Schlüssel erstellen" }).click();
  const key = await page.locator("#api-key").textContent();
  expect(key).toMatch(/^[0-9a-f]{64}$/);

  // As the backup binary does once it has pulled everything.
  const confirmed = await page.request.post("/api/backup/confirmed", {
    headers: { authorization: `Bearer ${key}` },
  });
  expect(confirmed.status()).toBe(204);

  await page.getByRole("link", { name: "Weiter" }).click();
  await expect(page).toHaveURL(/\/settings$/);
  const now = new Date();
  const today = [now.getUTCDate(), now.getUTCMonth() + 1]
    .map((n) => String(n).padStart(2, "0"))
    .concat(String(now.getUTCFullYear()))
    .join(".");
  await expect(page.locator(".api-key")).toContainText(`API-Schlüssel erstellt am ${today} um `);
  await expect(page.locator(".backup")).toContainText(`Letzte Sicherung bestätigt am ${today} um `);
  await expect(page.locator(".backup")).toHaveText(/UTC\.$/);
});
