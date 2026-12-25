// US-50: income and spending per category for a month, a year or chosen
// days, in the reporting currency; and this month's spending on the overview.
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const MONTHS = [
  "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September",
  "Oktober", "November", "Dezember",
];

// The report's totals: income, spending and their difference.
const totals = (page: Page) => page.locator(".report-totals dd");
// The lines of one side, each its name, share and amount.
const lines = (page: Page, side: "income" | "spending") =>
  page.locator(`.report-side.${side} .line:visible`);

test("the report is in the menu and opens on the current month", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Einnahmen und Ausgaben" }).click();

  await expect(page.locator("h1")).toHaveText("Einnahmen und Ausgaben");
  const now = new Date();
  await expect(page.locator(".period-name")).toHaveText(
    `${MONTHS[now.getMonth()]} ${now.getFullYear()}`,
  );
  await expect(page.getByRole("button", { name: "Monat" })).toHaveAttribute("aria-pressed", "true");
  // The ledger's transactions are years old.
  await expect(page.getByText("Keine Einnahmen und Ausgaben in diesem Zeitraum.")).toBeVisible();
});

test("a year shows each category with its subcategories, its share and the totals", async ({ page }) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  const now = new Date();
  for (let year = now.getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await expect(page.locator(".period-name")).toHaveText("2020");

  // 120 purchases of 100 kroner and Kiwi's 200 in Lebensmittel, its other
  // 100 in Haushalt; the transfer from N26 and the opening balances count
  // on neither side.
  await expect(totals(page)).toHaveText(["50.000,00 NOK", "12.300,00 NOK", "37.700,00 NOK"]);
  await expect(lines(page, "income")).toHaveText([/Gehalt\s*100 %\s*50.000,00\sNOK/]);
  await expect(lines(page, "spending")).toHaveText([/Haushalt\s*100 %\s*12.300,00\sNOK/]);

  await page.locator(".report-side.spending summary").first().click();
  await expect(lines(page, "spending")).toHaveText([
    /Haushalt\s*100 %\s*12.300,00\sNOK/,
    /Lebensmittel\s*99 %\s*12.200,00\sNOK/,
    // Kiwi's 100 kroner in Haushalt itself.
    /Haushalt direkt\s*1 %\s*100,00\sNOK/,
  ]);
});

test("a month is stepped back and forth, and switched to euros at once", async ({ page }) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  for (let year = new Date().getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await page.getByRole("button", { name: "Monat" }).click();
  await expect(page.locator(".period-name")).toHaveText("Januar 2020");
  await expect(lines(page, "spending")).toHaveText([/Haushalt\s*100 %\s*3.000,00\sNOK/]);

  await page.getByRole("button", { name: "Weiter" }).click();
  await expect(page.locator(".period-name")).toHaveText("Februar 2020");
  await expect(lines(page, "spending")).toHaveText([/Haushalt\s*100 %\s*3.200,00\sNOK/]);

  // At 11.75 kroner a euro, each amount on its own: 29 purchases of 8.51
  // euros, Kiwi's 17.02 and 8.51.
  await page.getByRole("button", { name: "EUR" }).click();
  await expect(totals(page).nth(1)).toHaveText("272,32\u00a0EUR");
  await page.getByRole("button", { name: "NOK" }).click();
  await expect(totals(page).nth(1)).toHaveText("3.200,00\u00a0NOK");
});

test("a period runs from a chosen first to a chosen last day", async ({ page }) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Zeitraum" }).click();
  await page.getByLabel("Vom").fill("2020-01-01");
  await page.getByLabel("Bis").fill("2020-01-10");

  // The salary on the 1st, and the purchases of the 2nd through the 10th.
  await expect(totals(page)).toHaveText(["50.000,00 NOK", "900,00 NOK", "49.100,00 NOK"]);
});

test("the overview shows this month's spending beside the monthly average and leads to the report", async ({
  page,
}) => {
  await page.clock.setFixedTime(new Date("2020-03-15T12:00:00"));
  await page.goto("/");

  const month = page.locator(".this-month");
  await expect(month.locator("h2")).toHaveText("Ausgaben diesen Monat");
  // 31 purchases in March; January's 30 and February's 29 and Kiwi's 300
  // over the twelve months before.
  await expect(month.locator(".spent")).toHaveText("3.100,00 NOK");
  await expect(month.locator(".average")).toHaveText(
    "Monatsdurchschnitt der 12 Monate davor: 516,67 NOK",
  );

  await month.locator(".spent").click();
  await expect(page).toHaveURL(/\/reports\/spending$/);
  await expect(page.locator(".period-name")).toHaveText("März 2020");
  await expect(totals(page).nth(1)).toHaveText("3.100,00 NOK");
});

// US-51: every total opens the transactions behind it.
const behind = (page: Page) => page.locator(".report-transactions");
const behindLines = (page: Page) => behind(page).locator(".report-lines > li");

const year2020 = async (page: Page) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  for (let year = new Date().getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await expect(page.locator(".period-name")).toHaveText("2020");
};

test("a category's total opens its transactions and its subcategories', newest first, adding up to it", async ({
  page,
}) => {
  await year2020(page);
  await page.getByRole("button", { name: "Buchungen: Haushalt", exact: true }).click();

  await expect(behind(page).locator("h2")).toHaveText("Buchungen: Haushalt");
  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 12.300,00 NOK");
  // 120 purchases, and of Kiwi's split both parts, each with its amount.
  await expect(behindLines(page)).toHaveCount(122);
  const newest = behindLines(page).first();
  await expect(newest.locator(".date")).toHaveText("30.04.2020");
  await expect(newest.locator(".account")).toHaveText("DNB brukskonto");
  await expect(newest.locator(".payee")).toHaveText("Rema 1000");
  await expect(newest.locator(".category")).toHaveText("Haushalt › Lebensmittel");
  // Spending is shown as what was spent, as on the report.
  await expect(newest.locator(".to-row .amount").first()).toHaveText("100,00 NOK");
  await expect(newest.locator(".converted")).toHaveText("100,00 NOK");
  const kiwi = behindLines(page).filter({ hasText: "Kiwi" });
  await expect(kiwi.locator(".category")).toHaveText([
    "Haushalt › Lebensmittel · 2 Teile",
    "Haushalt · 2 Teile",
  ]);
  await expect(kiwi.locator(".to-row .amount:not(.converted)")).toHaveText(["200,00 NOK", "100,00 NOK"]);
  // The report's totals stay above; its sides come back.
  await expect(totals(page)).toHaveText(["50.000,00 NOK", "12.300,00 NOK", "37.700,00 NOK"]);
  await page.getByRole("button", { name: "Zurück zum Bericht" }).click();
  await expect(behind(page)).toHaveCount(0);
  await expect(lines(page, "spending")).toHaveText([/Haushalt\s*100 %\s*12.300,00\sNOK/]);
});

test("a category's own line opens only its own, and a transaction leads to its row on its account", async ({
  page,
}) => {
  await year2020(page);
  await page.locator(".report-side.spending summary").first().click();
  await page.getByRole("button", { name: "Buchungen: Haushalt direkt" }).click();

  await expect(behindLines(page)).toHaveCount(1);
  await expect(behindLines(page).locator(".payee")).toHaveText("Kiwi");
  await behindLines(page).locator(".to-row").click();
  await expect(page).toHaveURL(new RegExp(`/accounts/${ACCOUNTS.dnbCurrent}\\?at=\\d+$`));
  await expect(page.locator(".transactions li.chosen .payee")).toHaveText("Kiwi");
});

test("in euros each transaction shows its amount in its account's currency and in euros", async ({ page }) => {
  await year2020(page);
  await page.getByRole("button", { name: "Monat" }).click();
  await page.getByRole("button", { name: "Weiter" }).click();
  await expect(page.locator(".period-name")).toHaveText("Februar 2020");
  await page.getByRole("button", { name: "EUR" }).click();
  await page.getByRole("button", { name: "Buchungen: Haushalt", exact: true }).click();

  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 272,32 EUR");
  const newest = behindLines(page).first();
  await expect(newest.locator(".to-row .amount:not(.converted)")).toHaveText("100,00 NOK");
  await expect(newest.locator(".converted")).toHaveText("8,51 EUR");
  await page.getByRole("button", { name: "NOK" }).click();
  await expect(behind(page).locator(".behind-total")).toHaveText("Gesamt: 3.200,00 NOK");
});
