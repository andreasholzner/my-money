// US-51: the category of a transaction behind a report's total is set right
// there, and the report follows at once. Runs last, as it changes
// categories; by then the category tree (US-43) has deleted Gehalt, so the
// salary is without a category, and the payees (US-37) have merged Kiwi
// into Rema 1000.
import { expect, type Page, test } from "@playwright/test";

const behind = (page: Page) => page.locator(".report-transactions");
const behindLines = (page: Page) => behind(page).locator(".report-lines > li");
const spendingLines = (page: Page) => page.locator(".report-side.spending .line:visible");

/// The report of January 2020.
const january2020 = async (page: Page) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  for (let year = new Date().getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await page.getByRole("button", { name: "Monat" }).click();
  await expect(page.locator(".period-name")).toHaveText("Januar 2020");
};

test("a category set on a transaction behind a total moves it, and the report follows at once", async ({
  page,
}) => {
  await january2020(page);
  await page.getByRole("button", { name: "Weiter" }).click();
  await expect(page.locator(".period-name")).toHaveText("Februar 2020");
  await page.locator(".report-side.spending summary").first().click();
  await page.getByRole("button", { name: "Buchungen: Lebensmittel" }).click();
  // 29 purchases and Kiwi's part.
  await expect(behindLines(page)).toHaveCount(30);
  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 3.100,00 NOK");

  const newest = behindLines(page).first();
  await expect(newest.locator(".date")).toHaveText("29.02.2020");
  await newest.locator(".category").click();
  await newest.locator(".category-tree").getByRole("button", { name: "Haushalt", exact: true }).click();

  await expect(behindLines(page)).toHaveCount(29);
  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 3.000,00 NOK");
  await expect(behindLines(page).first().locator(".date")).toHaveText("28.02.2020");

  // Kiwi's split is changed as a split; Kiwi is merged into Rema 1000 by
  // now (US-37).
  const kiwi = behindLines(page).filter({ hasText: "2 Teile" });
  await kiwi.locator(".category").click();
  await expect(kiwi.locator(".split-form")).toBeVisible();
  await kiwi.getByRole("button", { name: "Abbrechen" }).click();
  await expect(kiwi.locator(".split-form")).toHaveCount(0);

  await page.getByRole("button", { name: "Zurück zum Bericht" }).click();
  await page.locator(".report-side.spending summary").first().click();
  await expect(spendingLines(page)).toHaveText([
    /Haushalt\s*100 %\s*3.200,00\sNOK/,
    /Lebensmittel\s*94 %\s*3.000,00\sNOK/,
    /Haushalt direkt\s*6 %\s*200,00\sNOK/,
  ]);
});

test("the money without a category opens its transactions", async ({ page }) => {
  await january2020(page);
  await page.locator(".report-side.income").getByRole("button", { name: "Buchungen: Ohne Kategorie" }).click();

  await expect(behindLines(page)).toHaveCount(1);
  await expect(behindLines(page).locator(".payee")).toHaveText("Arbeitgeber AS");
  await expect(behindLines(page).locator(".category")).toHaveText("Kategorie wählen");
  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 50.000,00 NOK");
});
