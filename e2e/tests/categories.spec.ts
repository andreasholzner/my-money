// US-43: the category screen, from the menu, shows the tree; a category is
// created at the top and under another, moved with its subcategory, refused
// beside one of its name, merged into another, and deleted with a warning
// naming how many transactions are left without a category; also at phone
// width. Runs last, as it changes the categories.
import { expect, test } from "@playwright/test";

const categories = ".categories > li";

test("categories are created, nested, moved, merged and deleted", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Kategorien", exact: true }).click();
  await expect(page).toHaveURL(/\/categories$/);
  await expect(page.getByRole("heading", { name: "Kategorien" })).toBeVisible();
  await expect(page.locator(categories).locator(".name")).toHaveText(["Gehalt", "Haushalt", "Lebensmittel"]);
  await expect(page.locator(categories).filter({ hasText: "Lebensmittel" })).toHaveClass("depth-1");

  // A new one at the top, then one under it.
  await page.getByRole("button", { name: "Neue Kategorie" }).click();
  const create = page.locator(".category-form");
  await create.getByLabel("Deutscher Name").fill("Nebenkosten");
  await create.getByLabel("Norwegischer Name").fill("Ekstra kostnader");
  await create.getByRole("button", { name: "Speichern" }).click();
  const nebenkosten = page.locator(categories).filter({ hasText: "Nebenkosten" });
  await expect(nebenkosten.locator(".other-name")).toHaveText("Ekstra kostnader");
  await nebenkosten.getByRole("button", { name: "Unterkategorie" }).click();
  await nebenkosten.getByLabel("Deutscher Name").fill("Strom");
  await nebenkosten.getByLabel("Norwegischer Name").fill("Strøm");
  await nebenkosten.getByRole("button", { name: "Speichern" }).click();
  await expect(page.locator(categories).locator(".name")).toHaveText([
    "Gehalt",
    "Haushalt",
    "Lebensmittel",
    "Nebenkosten",
    "Strom",
  ]);

  // Moved under Haushalt, its subcategory along; not under its own.
  await nebenkosten.getByRole("button", { name: "Ändern" }).click();
  const under = nebenkosten.getByLabel("Unter");
  await expect(under.locator("option")).toHaveText(["Ganz oben", "Gehalt", "Haushalt", "Haushalt › Lebensmittel"]);
  await under.selectOption({ label: "Haushalt" });
  await nebenkosten.getByRole("button", { name: "Speichern" }).click();
  await expect(page.locator(categories).locator(".name")).toHaveText([
    "Gehalt",
    "Haushalt",
    "Lebensmittel",
    "Nebenkosten",
    "Strom",
  ]);
  await expect(page.locator(categories).filter({ hasText: "Strom" })).toHaveClass("depth-2");

  // Not beside one of its name, whatever its case.
  const strom = page.locator(categories).filter({ hasText: "Strom" });
  await strom.getByRole("button", { name: "Ändern" }).click();
  await strom.getByLabel("Unter").selectOption({ label: "Haushalt" });
  await strom.getByLabel("Deutscher Name").fill("lebensmittel");
  await strom.getByRole("button", { name: "Speichern" }).click();
  await expect(strom.getByRole("alert")).toContainText("gibt es schon");
  await strom.getByRole("button", { name: "Abbrechen" }).click();

  // Merged: Strom into Nebenkosten, which then has no subcategory left.
  await strom.getByRole("button", { name: "Zusammenführen" }).click();
  await strom.getByLabel("Zusammenführen mit").selectOption({ label: "Haushalt › Nebenkosten" });
  await strom.getByRole("button", { name: "Zusammenführen" }).click();
  await expect(page.locator(categories).locator(".name")).toHaveText([
    "Gehalt",
    "Haushalt",
    "Lebensmittel",
    "Nebenkosten",
  ]);

  // At phone width, the form fits, wants both names, and Gehalt is
  // deleted, warned of its transactions.
  await page.setViewportSize({ width: 412, height: 915 });
  const lebensmittel = page.locator(categories).filter({ has: page.getByText("Lebensmittel", { exact: true }) });
  await lebensmittel.getByRole("button", { name: "Ändern" }).click();
  await lebensmittel.getByLabel("Norwegischer Name").fill("  ");
  await lebensmittel.getByRole("button", { name: "Speichern" }).click();
  await expect(lebensmittel.getByRole("alert")).toContainText("norwegischen Namen");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(412);
  await lebensmittel.getByRole("button", { name: "Abbrechen" }).click();
  const gehalt = page.locator(categories).filter({ hasText: "Gehalt" });
  await expect(gehalt.locator(".count")).toHaveText(/\d+ Buchung/);
  await gehalt.getByRole("button", { name: "Löschen" }).click();
  await expect(gehalt.getByRole("alert")).toContainText("ohne Kategorie");
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(412);
  await gehalt.getByRole("button", { name: "Löschen" }).click();
  await expect(page.locator(categories).locator(".name")).toHaveText(["Haushalt", "Lebensmittel", "Nebenkosten"]);
});
