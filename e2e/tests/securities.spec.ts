// US-61: every security of every depot in one table, grouped under its
// depot, sold ones behind a switch.
import { expect, test } from "@playwright/test";

const rows = "table.securities tbody tr.security";

test("each security held shows its units, cost, value at the latest price and its gains", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Wertpapiere" }).click();

  await expect(page.locator("h1")).toHaveText("Wertpapiere");
  await expect(page.locator(".depot h2")).toHaveText(["Depot"]);
  await expect(page.locator(rows)).toHaveCount(1);
  const held = page.locator(rows).first();
  await expect(held.locator("td, th")).toHaveText([
    "Weltfonds",
    "10",
    "1.000,00 EUR",
    "120,00 EUR 31.12.2024, aus KMyMoney",
    "1.200,00 EUR",
    "200,00 EUR",
    "0,00 EUR",
    "25,00 EUR",
    "225,00 EUR",
  ]);
  // The depot's total counts the sold security's gain too.
  await expect(page.locator("tfoot tr.total .total-gain")).toHaveText("325,00 EUR");
});

test("sold securities are hidden until the switch shows them", async ({ page }) => {
  await page.goto("/securities");
  await expect(page.locator(rows)).toHaveCount(1);

  await page.getByRole("button", { name: "Verkaufte Wertpapiere zeigen" }).click();

  const sold = page.locator(`${rows}.sold`);
  await expect(sold.locator("th")).toHaveText("Altfonds (verkauft)");
  await expect(sold.locator(".units")).toHaveText("0");
  await expect(sold.locator(".total-gain")).toHaveText("100,00 EUR");
  await page.getByRole("button", { name: "Verkaufte Wertpapiere ausblenden" }).click();
  await expect(page.locator(rows)).toHaveCount(1);
});

test("the total over all depots is in the reporting currency", async ({ page }) => {
  await page.goto("/securities");
  const total = page.locator(".securities-total .totals .value");
  // 1,200 EUR at Norges Bank's 11.75.
  await expect(total).toHaveText("14.100,00 NOK");

  await page.getByRole("button", { name: "EUR" }).click();

  await expect(total).toHaveText("1.200,00 EUR");
});
