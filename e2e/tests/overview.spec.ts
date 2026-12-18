// US-70: the start screen is an overview of every open account, grouped by
// bank, the house loan apart, with the net worth in each currency.
import { expect, test } from "@playwright/test";

test("the start screen shows every open account with its balance, grouped by bank, the loan apart", async ({
  page,
}) => {
  await page.goto("/");

  await expect(page.locator("h1")).toHaveText("Übersicht");
  await expect(page.locator("section.group h2")).toHaveText(["DNB", "N26", "Ohne Bank", "Kredite"]);
  await expect(page.locator(".accounts li .name")).toHaveText([
    "DNB brukskonto",
    "DNB sparekonto",
    "N26 Konto",
    "Bargeld",
    "Huslån",
  ]);
  await expect(page.locator(".accounts li .amount")).toHaveText([
    "43.450,00 NOK",
    "10.000,00 NOK",
    "500,00 EUR",
    "20,00 EUR",
    "-2.000.000,00 NOK",
  ]);
  // The depot is left out until US-61 adds it.
  await expect(page.getByText("Depot")).toHaveCount(0);
});

test("the net worth per currency counts the accounts positive and the loan negative", async ({
  page,
}) => {
  await page.goto("/");

  await expect(page.locator(".net-worth h2")).toHaveText("Vermögen");
  await expect(page.locator(".net-worth li")).toHaveText(["520,00 EUR", "-1.946.550,00 NOK"]);
});

test("closed accounts are left out until one tap shows them", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".accounts li")).toHaveCount(5);
  await expect(page.getByText("Altes Sparbuch")).toHaveCount(0);

  await page.getByRole("button", { name: "Aufgelöste Konten zeigen" }).click();

  const closed = page.locator(".accounts li.closed");
  await expect(closed.locator(".name")).toHaveText("Altes Sparbuch (aufgelöst)");
  await expect(closed.locator(".amount")).toHaveText("0,00 EUR");
  await page.getByRole("button", { name: "Aufgelöste Konten ausblenden" }).click();
  await expect(page.getByText("Altes Sparbuch")).toHaveCount(0);
});

test("each account leads to its transactions", async ({ page }) => {
  await page.goto("/");

  await page.getByRole("link", { name: /N26 Konto/ }).click();

  await expect(page).toHaveURL(/\/accounts\/3/);
  await expect(page.locator("h1")).toHaveText("N26 Konto");
});

test("the header leads to the settings and switches to Norwegian, which the overview then speaks", async ({
  page,
}) => {
  await page.goto("/");
  await expect(page.getByRole("link", { name: "Einstellungen" })).toHaveAttribute("href", "/settings");

  await page.getByRole("button", { name: "Norsk" }).click();

  await expect(page).toHaveURL(/\/$/);
  await expect(page.locator("html")).toHaveAttribute("lang", "nb");
  await expect(page.locator("h1")).toHaveText("Oversikt");
  await expect(page.locator("section.group h2")).toHaveText(["DNB", "N26", "Uten bank", "Lån"]);
  await expect(page.locator(".net-worth h2")).toHaveText("Formue");
  await expect(page.locator(".net-worth li")).toHaveText(["520,00 EUR", "−1 946 550,00 NOK"]);
  // Back to German, for the other tests on the same device.
  await page.getByRole("button", { name: "Deutsch" }).click();
  await expect(page.locator("h1")).toHaveText("Übersicht");
});
