// US-72: the settings and the language switch sit in a menu behind ☰.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

test("the menu button sits left of MyMoney and opens the menu with the settings", async ({ page }) => {
  await page.goto("/");
  const menuButton = page.getByRole("button", { name: "Menü" });
  const home = page.getByRole("link", { name: "MyMoney" });
  await expect(menuButton).toHaveText("☰");
  const [button, name] = [(await menuButton.boundingBox())!, (await home.boundingBox())!];
  expect(button.x + button.width).toBeLessThanOrEqual(name.x);

  const settings = page.getByRole("link", { name: "Einstellungen" });
  await expect(settings).toBeHidden();
  await expect(page.getByRole("button", { name: "Norsk" })).toBeHidden();

  await menuButton.click();
  await expect(settings).toBeVisible();
  await expect(settings).toHaveAttribute("href", "/settings");
});

test("a click elsewhere on the page closes the menu, and only the menu", async ({ page }) => {
  await page.goto("/");
  const menuButton = page.getByRole("button", { name: "Menü" });
  await menuButton.click();
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeVisible();

  // On the list of accounts, below the menu.
  const viewport = page.viewportSize()!;
  await page.mouse.click(viewport.width - 20, viewport.height - 20);

  await expect(menuButton).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeHidden();
  await expect(page).toHaveURL(/\/$/);
});

test("a second click on the menu button closes the menu", async ({ page }) => {
  await page.goto("/");
  const menuButton = page.getByRole("button", { name: "Menü" });
  await menuButton.click();
  await expect(menuButton).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeVisible();

  await menuButton.click();

  await expect(menuButton).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeHidden();
  await expect(page.getByRole("button", { name: "Norsk" })).toBeHidden();
});

test("the menu switches to Norwegian, which the overview then speaks, and is closed afterwards", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("button", { name: "Norsk" }).click();

  await expect(page).toHaveURL(/\/$/);
  await expect(page.locator("html")).toHaveAttribute("lang", "nb");
  await expect(page.locator("h1")).toHaveText("Oversikt");
  await expect(page.locator("section.group h2")).toHaveText(["DNB", "N26", "Uten bank"]);
  await expect(page.locator(".net-worth h2")).toHaveText("Formue");
  await expect(page.locator(".net-worth li")).toHaveText(["1 720,00 EUR", "−1 946 550,00 NOK"]);
  const menuButton = page.getByRole("button", { name: "Meny" });
  await expect(menuButton).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Innstillinger" })).toBeHidden();

  // Back to German, for the other tests on the same device.
  await menuButton.click();
  await page.getByRole("button", { name: "Deutsch" }).click();
  await expect(page.locator("h1")).toHaveText("Übersicht");
});

test("coming back from the settings finds the menu closed", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Einstellungen" }).click();
  await expect(page).toHaveURL(/\/settings$/);

  await page.goBack();

  await expect(page.locator("h1")).toHaveText("Übersicht");
  await expect(page.getByRole("button", { name: "Menü" })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeHidden();
});

test("going to another screen closes the menu", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  await page.getByRole("button", { name: "Menü" }).click();
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeVisible();

  await page.getByRole("link", { name: "MyMoney" }).click();

  await expect(page.locator("h1")).toHaveText("Übersicht");
  await expect(page.getByRole("button", { name: "Menü" })).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toBeHidden();
});
