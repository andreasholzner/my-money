// US-70: the start screen is an overview of every open account, grouped by
// bank, with the net worth in each currency.
import { expect, test } from "@playwright/test";

// US-75: the ledger's transactions are years old, so the banks come by name
// and the accounts by balance, the house loan under its bank, no bank last.
// US-61: the depot is listed under its bank with the value of its
// securities, counted in the net worth, and leads to them.
test("the start screen shows every open account with its balance, grouped by bank", async ({
  page,
}) => {
  await page.goto("/");

  await expect(page.locator("h1")).toHaveText("Übersicht");
  await expect(page.locator("section.group h2")).toHaveText(["DNB", "N26", "Ohne Bank"]);
  await expect(page.locator(".accounts li .name")).toHaveText([
    "DNB brukskonto",
    "DNB sparekonto",
    "Huslån",
    "Depot",
    "N26 Konto",
    "Bargeld",
  ]);
  await expect(page.locator(".accounts li .amount")).toHaveText([
    "43.450,00 NOK",
    "10.000,00 NOK",
    "-2.000.000,00 NOK",
    "1.200,00 EUR",
    "500,00 EUR",
    "20,00 EUR",
  ]);
});

test("the net worth per currency counts the accounts positive and the loan negative", async ({
  page,
}) => {
  await page.goto("/");

  await expect(page.locator(".net-worth h2")).toHaveText("Vermögen");
  await expect(page.locator(".net-worth li")).toHaveText(["1.720,00 EUR", "-1.946.550,00 NOK"]);
});

test("closed accounts are left out until one tap shows them", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".accounts li")).toHaveCount(6);
  await expect(page.getByText("Altes Sparbuch")).toHaveCount(0);

  await page.getByRole("button", { name: "Aufgelöste Konten zeigen" }).click();

  const closed = page.locator(".accounts li.closed");
  await expect(closed.locator(".name")).toHaveText([
    "Altes Sparbuch (aufgelöst)",
    "Dollarkonto (aufgelöst)",
  ]);
  await expect(closed.locator(".amount")).toHaveText(["0,00 EUR", "0,00 USD"]);
  await page.getByRole("button", { name: "Aufgelöste Konten ausblenden" }).click();
  await expect(page.locator(".accounts li.closed")).toHaveCount(0);
});

// US-76: a currency only closed accounts are in shows with them.
test("a currency only closed accounts are in shows in the net worth only while they are shown", async ({
  page,
}) => {
  await page.goto("/");
  await expect(page.locator(".net-worth li")).toHaveText(["1.720,00 EUR", "-1.946.550,00 NOK"]);

  await page.getByRole("button", { name: "Aufgelöste Konten zeigen" }).click();
  await expect(page.locator(".net-worth li")).toHaveText([
    "1.720,00 EUR",
    "-1.946.550,00 NOK",
    "0,00 USD",
  ]);

  await page.getByRole("button", { name: "Aufgelöste Konten ausblenden" }).click();
  await expect(page.locator(".net-worth li")).toHaveText(["1.720,00 EUR", "-1.946.550,00 NOK"]);
});

test("a depot leads to its securities", async ({ page }) => {
  await page.goto("/");

  await page.getByRole("link", { name: /^Depot/ }).click();

  await expect(page.locator("h1")).toHaveText("Wertpapiere");
});

test("each account leads to its transactions", async ({ page }) => {
  await page.goto("/");

  await page.getByRole("link", { name: /N26 Konto/ }).click();

  await expect(page).toHaveURL(/\/accounts\/3/);
  await expect(page.locator("h1")).toHaveText("N26 Konto");
});
