// US-42: a transaction is split into parts, each with a category, an amount
// and a note of its own, the last holding what is left; started from the
// category picker on its line, changed from its details, and undone. Runs
// after setting categories (US-41), last, as it changes categories.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const rows = ".transactions li.row";

test("a purchase is split into parts with notes, the last holding what is left, and undone", async ({ page }) => {
  const response = await page.request.get(`/api/accounts/${ACCOUNTS.dnbCurrent}/transactions?until=2020-01-03`);
  const id = (await response.json()).rows[0].id;
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}?at=${id}`);
  const purchase = page.locator(rows).first();
  await expect(purchase.locator(".line .category")).toHaveText("Haushalt › Lebensmittel");

  await purchase.locator(".line .category").click();
  await purchase.locator(".category-picker").getByRole("button", { name: "Aufteilen" }).click();
  const form = purchase.locator(".split-form");
  const parts = form.locator(".part");
  // Its category is the first part's; the last holds what is left.
  await expect(parts).toHaveCount(2);
  await expect(parts.nth(0).getByLabel("Kategorie")).toHaveValue("2");
  await expect(form.getByRole("button", { name: "Speichern" })).toBeDisabled();

  // Without a sign in the purchase's direction, with one as signed.
  await parts.nth(0).getByLabel("Betrag").fill("60");
  await parts.nth(0).getByLabel("Notiz").fill("Brot");
  await parts.nth(1).getByLabel("Kategorie").selectOption("1");
  await expect(parts.nth(1).locator(".left .amount")).toHaveText("-40,00 NOK");
  await form.getByRole("button", { name: "Teil hinzufügen" }).click();
  await expect(parts).toHaveCount(3);
  await parts.nth(1).getByLabel("Kategorie").selectOption("1");
  await parts.nth(1).getByLabel("Betrag").fill("+10");
  await parts.nth(1).getByLabel("Notiz").fill("Pfand");
  await expect(parts.nth(2).locator(".left .amount")).toHaveText("-50,00 NOK");
  await form.getByRole("button", { name: "Speichern" }).click();

  await expect(form).toHaveCount(0);
  await expect(purchase.locator(".line .category")).toHaveText("Haushalt › Lebensmittel, Haushalt, Haushalt");

  await page.reload();
  const split = page.locator(rows).first();
  await split.locator(".line").click();
  await expect(split.locator(".details .splits li")).toHaveText([
    "Haushalt › Lebensmittel · Brot -60,00 NOK",
    "Haushalt · Pfand 10,00 NOK",
    "Haushalt -50,00 NOK",
  ]);

  // Undone, the first part's category is the whole purchase's.
  await split.locator(".details").getByRole("button", { name: "Aufteilung ändern" }).click();
  await expect(split.locator(".split-form .part").nth(1).getByLabel("Betrag")).toHaveValue("+10,00");
  await split.getByRole("button", { name: "Aufteilung aufheben" }).click();
  await expect(split.locator(".line .category")).toHaveText("Haushalt › Lebensmittel");
  await page.reload();
  await expect(page.locator(rows).first().locator(".line .category")).toHaveText("Haushalt › Lebensmittel");
});

test("a transaction is split on the phone without the page growing wider", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 915 });
  const response = await page.request.get(`/api/accounts/${ACCOUNTS.dnbCurrent}/transactions?until=2020-01-04`);
  const id = (await response.json()).rows[0].id;
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}?at=${id}`);
  const purchase = page.locator(rows).first();
  await purchase.locator(".line .category").click();
  await purchase.getByRole("button", { name: "Aufteilen" }).click();
  await purchase.locator(".split-form").getByRole("button", { name: "Teil hinzufügen" }).click();
  await expect(purchase.locator(".split-form .part")).toHaveCount(3);
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(412);
  await purchase.locator(".split-form").getByRole("button", { name: "Abbrechen" }).click();
  await expect(purchase.locator(".split-form")).toHaveCount(0);
});
