// US-11, US-12: the things to do, as notifications in every screen's header.
// The ledger under test has never had a backup confirmed, so the backup's
// line is due. Dismissing changes the server for every test after it: that
// is in dismissing.spec.ts, which runs last.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

test("every screen's header shows the number of lines due", async ({ page }) => {
  for (const path of ["/", `/accounts/${ACCOUNTS.n26}`, "/settings"]) {
    await page.goto(path);
    const notifications = page.locator("header").getByRole("button", { name: "Zu erledigen" });
    await expect(notifications.locator(".count")).toHaveText("1");
  }
});

test("a click elsewhere on the page closes the panel, and only the panel", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  const panel = page.locator("#things-to-do");
  await notifications.click();
  await expect(panel).toBeVisible();

  // On the list of accounts, below the panel.
  const viewport = page.viewportSize()!;
  await page.mouse.click(20, viewport.height - 20);

  await expect(notifications).toHaveAttribute("aria-expanded", "false");
  await expect(panel).toBeHidden();
  await expect(page).toHaveURL(/\/$/);
});

test("the panel has the backup's line, which leads to the settings", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  const panel = page.locator("#things-to-do");
  await expect(panel).toBeHidden();

  await notifications.click();

  await expect(notifications).toHaveAttribute("aria-expanded", "true");
  const line = panel.getByRole("link", { name: "Noch keine Sicherung bestätigt" });
  await expect(panel.locator("li")).toHaveCount(1);
  await line.click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.locator("h1")).toHaveText("Einstellungen");
  await expect(panel).toBeHidden();
});

test("a second click closes the panel, and opening it closes the menu", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  const menuButton = page.getByRole("button", { name: "Menü" });
  await menuButton.click();
  await expect(page.locator("#menu")).toBeVisible();

  await notifications.click();
  await expect(page.locator("#things-to-do")).toBeVisible();
  await expect(page.locator("#menu")).toBeHidden();

  await notifications.click();
  await expect(page.locator("#things-to-do")).toBeHidden();
});

test("the things to do speak Norwegian once switched", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("button", { name: "Norsk" }).click();
  await expect(page.locator("h1")).toHaveText("Oversikt");

  await page.getByRole("button", { name: "Å gjøre" }).click();

  await expect(page.locator("#things-to-do").getByRole("link")).toHaveText(
    "Ingen sikkerhetskopi bekreftet ennå",
  );
  await expect(page.getByRole("button", { name: "Skjul" })).toBeVisible();
});
