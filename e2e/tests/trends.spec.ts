// US-52: chosen categories per month or per year over all years, as a chart
// and a table, each month or year leading to its transactions.
import { expect, type Page, test } from "@playwright/test";
import { BASE_URL } from "../server";

// The table's row of a month or year: its name, then a cell per category.
const row = (page: Page, name: string) =>
  page.locator(".trend-table tbody tr").filter({ has: page.locator("th", { hasText: name }) });

// Chooses each category by its name in the tree, indented by its depth.
const choose = async (page: Page, ...names: string[]) => {
  for (const name of names) {
    await page.getByLabel("Kategorie hinzufügen …").selectOption({ label: name });
    await expect(
      page.locator(".trend-choice li .name").filter({ hasText: new RegExp(`${name.trim()}$`) }),
    ).toBeVisible();
  }
};
const FOOD = "\u00a0\u00a0\u00a0Lebensmittel";

test.beforeEach(async ({ page }) => {
  // Mid-March 2020: the purchases of the whole month count.
  await page.clock.setFixedTime(new Date("2020-03-15T12:00:00"));
});

test("the trends are in the menu, and the categories chosen are remembered", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Entwicklung der Kategorien" }).click();

  await expect(page.locator("h1")).toHaveText("Entwicklung der Kategorien");
  await expect(page.getByText("Wähle bis zu sechs Kategorien")).toBeVisible();

  await choose(page, "Haushalt", "Gehalt");
  await page.getByRole("button", { name: "Jahr" }).click();
  await expect(page.locator(".trend-chart .trend")).toHaveCount(2);
  // 120 purchases of 100 kroner and Kiwi's 300, the year counted whole;
  // from the first transaction's year, 2004, through 2020.
  await expect(row(page, "2020").locator("td")).toHaveText([/^12\.300,00\sNOK$/, /^50\.000,00\sNOK$/]);
  await expect(row(page, "2020").locator("th")).toHaveText("2020 (noch nicht abgeschlossen)");
  await expect(page.locator(".trend-table tbody tr")).toHaveCount(17);

  await page.reload();
  await expect(page.locator(".trend-choice li")).toHaveText([/Haushalt/, /Gehalt/]);
  await expect(page.getByRole("button", { name: "Jahr" })).toHaveAttribute("aria-pressed", "true");

  await page.getByRole("button", { name: "Haushalt entfernen" }).click();
  await expect(page.locator(".trend-choice li")).toHaveText([/Gehalt/]);
  await expect(page.locator(".trend-chart .trend")).toHaveCount(1);
});

test("per month each category has its moving average, and a month opens its transactions", async ({
  page,
}) => {
  await page.goto("/reports/trends");
  await choose(page, "Haushalt", FOOD);
  await page.getByRole("button", { name: "Monat" }).click();

  // Each line, and its moving average.
  await expect(page.locator(".trend-chart .trend .average")).toHaveCount(2);
  // Kiwi's 100 kroner in Haushalt itself; Lebensmittel's own 200.
  await expect(row(page, "Februar 2020").locator("td button")).toHaveText([
    "3.200,00 NOK",
    "3.100,00 NOK",
  ]);
  await expect(row(page, "März 2020").locator("th")).toHaveText("März 2020 (noch nicht abgeschlossen)");
  // Over the twelve months to February 2020: January's 3,000 and February's
  // 3,200.
  await expect(row(page, "Februar 2020").locator("td").first().locator(".average")).toHaveText(
    "Ø 516,67 NOK",
  );
  await expect(row(page, "März 2020").locator(".average")).toHaveCount(0);

  await row(page, "Februar 2020").locator("td button").first().click();
  const behind = page.locator(".report-transactions");
  await expect(behind.locator("h2")).toHaveText("Buchungen: Haushalt · Februar 2020");
  await expect(behind.locator(".behind-total")).toHaveText("Gesamt: 3.200,00 NOK");
  // 29 purchases and both parts of Kiwi's.
  await expect(behind.locator(".report-lines > li")).toHaveCount(31);
  await expect(page.locator(".trend-table")).toHaveCount(0);

  await page.getByRole("button", { name: "Zurück zum Bericht" }).click();
  await expect(page.locator(".trend-table")).toBeVisible();
});

test("a month on the chart shows each category's amount, which opens its transactions", async ({ page }) => {
  await page.goto("/reports/trends");
  await choose(page, "Haushalt");
  await page.getByRole("button", { name: "Monat" }).click();

  await page.locator(".trend-chart .hit").last().click();
  const readout = page.locator(".trend-readout");
  await expect(readout.locator("h2")).toHaveText("März 2020 (noch nicht abgeschlossen)");
  await readout.getByRole("button", { name: "3.100,00 NOK" }).click();
  await expect(page.locator(".report-transactions h2")).toHaveText("Buchungen: Haushalt · März 2020");
  await expect(page.locator(".report-transactions .behind-total")).toHaveText("Gesamt: 3.100,00 NOK");
});

test("the trends switch to euros at once", async ({ page }) => {
  await page.goto("/reports/trends");
  await choose(page, "Haushalt");
  await page.getByRole("button", { name: "Monat" }).click();

  // At 11.75 kroner a euro, each amount on its own: 29 purchases of 8.51
  // euros, Kiwi's 17.02 and 8.51.
  await page.getByRole("button", { name: "EUR" }).click();
  await expect(row(page, "Februar 2020").locator("td button")).toHaveText(["272,32 EUR"]);
  await page.getByRole("button", { name: "NOK" }).click();
});

test("a category deleted since it was chosen is gone from the choice", async ({ page, context }) => {
  await context.addCookies([
    { name: "my_money_trend_choice", value: "year-999.1", url: BASE_URL },
  ]);
  await page.goto("/reports/trends");

  await expect(page.locator(".trend-choice li")).toHaveText([/Haushalt/]);
  await expect(page.locator(".trend-table thead th")).toHaveText(["Jahr", /Haushalt/]);
});
