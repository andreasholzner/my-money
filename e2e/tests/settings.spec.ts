// US-8, US-12: the settings, a screen of the app. Making an API key is in
// dismissing.spec.ts, which runs last: it changes what this screen shows.
import { expect, test } from "@playwright/test";

test("the settings show the API key's state, the backup's and the actions", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Einstellungen" }).click();

  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.locator("h1")).toHaveText("Einstellungen");
  await expect(page.locator(".api-key")).toHaveText("Kein API-Schlüssel vorhanden.");
  await expect(page.locator(".backup")).toHaveText("Noch keine Sicherung bestätigt.");
  await expect(page.locator('form[action="/settings/api-key"]')).toHaveAttribute("method", "post");
  await expect(page.getByRole("button", { name: "Neuen API-Schlüssel erstellen" })).toBeVisible();
  await expect(page.locator('form[action="/log-out-everywhere"]')).toHaveAttribute("method", "post");
  await expect(page.getByRole("button", { name: "Auf allen Geräten abmelden" })).toBeVisible();
});

test("the settings switch to Norwegian and stay the settings", async ({ page }) => {
  await page.goto("/settings");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("button", { name: "Norsk" }).click();

  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.locator("h1")).toHaveText("Innstillinger");
  await expect(page.locator(".api-key")).toHaveText("Ingen API-nøkkel ennå.");
  await expect(page.locator(".backup")).toHaveText("Ingen sikkerhetskopi bekreftet ennå.");
  await expect(page.getByRole("button", { name: "Logg ut på alle enheter" })).toBeVisible();
});
