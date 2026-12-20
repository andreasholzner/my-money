// US-22: refiling, run last (see playwright.config.ts), as the filing
// (to-file.spec.ts) left the archive: it changes filings and numbers, and
// files everything again, so nothing is left to file.
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

test.describe.configure({ mode: "serial" });

/** Opens the document `entry` of the account `id` in the archive. */
async function open(page: Page, id: number, entry: string) {
  await page.goto(`/archive?account=${id}`);
  await page.locator(`#account-${id}`).getByRole("link", { name: entry }).click();
  await expect(page.locator("h1")).toHaveText(entry);
}

/** The card of the document uploaded as `file` in the list to file. */
const card = (page: Page, file: string) =>
  page.locator(".document-to-file", { has: page.locator("h2", { hasText: file }) });

test("a statement the app recognized says it is filed as the app read it, and offers no refiling", async ({ page }) => {
  await open(page, ACCOUNTS.dnbCurrent, "Kontoauszug 01.01.2025–31.01.2025");

  await expect(page.locator(".read-from-document")).toHaveText(
    "Die App hat die Ablage aus dem Kontoauszug gelesen; von Hand wird sie nicht geändert.",
  );
  await expect(page.locator(".refile")).toHaveCount(0);
});

test("a document filed by hand is refiled with the filing form, filled in with its filing", async ({ page }) => {
  await open(page, ACCOUNTS.dnbCurrent, "Brief 20.02.2025");
  const form = page.locator(".refile");
  await expect(form.getByLabel("Bank", { exact: true })).toHaveValue("DNB");
  await expect(form.getByLabel("Konto", { exact: true })).toHaveValue("DNB brukskonto");
  await expect(form.getByLabel("Dokumentart")).toHaveValue("letter");
  await expect(form.getByLabel("Datum")).toHaveValue("2025-02-20");

  await form.getByLabel("Datum").fill("2025-02-21");
  await form.getByRole("button", { name: "Ablegen" }).click();

  await expect(form.getByRole("status")).toHaveText("Neu abgelegt.");
  await expect(page.locator("h1")).toHaveText("Brief 21.02.2025");
  await expect(page.locator(".filed-by")).toHaveText("Von Hand abgelegt.");
});

test("a recognized bank document is sent back to the list, where it is filed again", async ({ page }) => {
  await open(page, ACCOUNTS.n26, "Entgeltaufstellung 17.03.2025");

  await page.getByRole("button", { name: "Zurück zu den abzulegenden Dokumenten" }).click();

  await expect(page).toHaveURL(/\/to-file$/);
  const fees = card(page, "n26-fee-statement.pdf");
  await expect(fees.locator(".was")).toHaveText(
    "Abgelegt war es unter N26 · N26 Konto · Entgeltaufstellung 17.03.2025",
  );
  await fees.getByRole("button", { name: "Ablegen" }).click();
  await expect(page.getByText("Nichts abzulegen.")).toBeVisible();
  await open(page, ACCOUNTS.n26, "Entgeltaufstellung 17.03.2025");
  await expect(page.locator(".filed-by")).toHaveText("Von Hand abgelegt.");
});

test("an account's number is corrected on its page, and its statements follow it", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.dnbSavings}`);
  await page.getByRole("button", { name: "Nummer ändern" }).click();
  const number = page.getByLabel("Kontonummer");
  await expect(number).toHaveValue("1234.60.11112");

  // Another account's number is refused.
  await number.fill("1234.56.78903");
  await page.getByRole("button", { name: "Speichern" }).click();
  await expect(page.getByRole("alert")).toHaveText("Das Konto DNB brukskonto hat diese Nummer schon.");

  // Without its number and IBAN, which it took from the statement filed
  // under it, the statement waits to be filed.
  const iban = page.getByLabel("IBAN");
  await expect(iban).toHaveValue("NO3412346011112");
  await number.fill("");
  await iban.fill("");
  await page.getByRole("button", { name: "Speichern" }).click();
  await expect(page.locator(".account-number")).toHaveText("Keine Kontonummer");
  await page.goto("/to-file");
  await expect(card(page, "dnb-savings.pdf")).toHaveCount(1);

  // Given back, they take the statement back.
  await page.goto(`/accounts/${ACCOUNTS.dnbSavings}`);
  await page.getByRole("button", { name: "Nummer ändern" }).click();
  await page.getByLabel("Kontonummer").fill("1234.60.11112");
  await page.getByLabel("IBAN").fill("NO34 1234 6011 112");
  await page.getByRole("button", { name: "Speichern" }).click();
  await expect(page.locator(".account-number")).toHaveText("Kontonummer: 1234.60.11112");
  await expect(page.locator(".account-iban")).toHaveText("IBAN: NO34 1234 6011 112");
  await page.goto("/to-file");
  await expect(page.getByText("Nichts abzulegen.")).toBeVisible();
});
