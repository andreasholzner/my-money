// US-17, US-18, US-19, US-21: several statements and a bank document chosen
// at once on the upload screen, each recognized and filed under the account
// with its number, or kept to file, one line per file; a statement filed is
// imported (US-23, US-25). The phone's own file picker is checked by
// the owner. What is kept to file is filed in to-file.spec.ts.
import path from "node:path";
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";
import { REPO } from "../server";

const sample = (name: string) => path.join(REPO, "testdata", "statements", `${name}.pdf`);
const document = (name: string) => path.join(REPO, "testdata", "documents", `${name}.pdf`);
const letter = document("letter");

test("the menu leads to the upload screen, where a batch gets a line per file", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Dokumente hochladen" }).click();
  await expect(page).toHaveURL(/\/upload$/);
  await expect(page.locator("h1")).toHaveText("Dokumente hochladen");

  await page
    .getByLabel("PDFs oder Zips auswählen")
    .setInputFiles([
      sample("dnb-current"),
      sample("n26"),
      sample("dnb-savings"),
      letter,
      document("n26-fee-statement"),
    ]);

  const lines = page.locator(".upload-lines li");
  await expect(lines).toHaveText([
    "dnb-current.pdfAbgelegt: DNB · DNB brukskonto · 01.01.2025–31.01.2025 · 18 Buchungen importiert",
    "n26.pdfAbgelegt: N26 · N26 Konto · 01.01.2025–31.01.2025 · 8 Buchungen importiert",
    "dnb-savings.pdfZum Ablegen: DNB · 1234.60.11112 · 01.01.2025–31.12.2025, kein Konto mit dieser Nummer",
    "letter.pdfZum Ablegen: nicht erkannt",
    "n26-fee-statement.pdfAbgelegt: N26 · N26 Konto · Entgeltaufstellung 17.03.2025",
  ]);
  await expect(lines.nth(0)).toHaveClass("filed");
  await expect(lines.nth(2)).toHaveClass("to-file");
  // What was kept is asked about in the list to file.
  await expect(page.getByRole("link", { name: "Zu den abzulegenden Dokumenten" })).toBeVisible();

  // The same statement again: already there, under the name it came as.
  await page.getByLabel("PDFs oder Zips auswählen").setInputFiles([sample("dnb-current")]);
  await expect(lines).toHaveText([
    "dnb-current.pdfSchon vorhanden als dnb-current.pdf: DNB · DNB brukskonto · 01.01.2025–31.01.2025",
  ]);

  // US-23: the statement's transactions are on its account, with their
  // statement text, and what the statement prints of them besides in their
  // details. US-35: the payee is the text cleaned, the text stays as
  // printed.
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);
  const card = page.locator(".transactions li.row").filter({ hasText: "Ticketingpayments" });
  await expect(card.locator(".payee")).toHaveText("Ticketingpayments");
  await expect(card.locator(".text")).toHaveText(
    "Visa · Eur 20,22 Ticketingpayments · Valutakurs: 12,1454",
  );
  await expect(card.locator(".amount")).toHaveText("-245,58");
  await card.locator(".line").click();
  await expect(card.locator(".details dd")).toContainText([
    "22.01.2025",
    "23.01.2025",
    "20,22 EUR",
    "12,1454",
    "785113779",
  ]);

  // US-25: so are N26's, with the other party, the kind of transaction, the
  // other party's IBAN and BIC and the reference from the lines below it.
  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  const debit = page.locator(".transactions li.row").filter({ hasText: "Beitrag 2025" });
  await expect(debit.locator(".amount")).toHaveText("-98,00");
  await debit.locator(".line").click();
  await expect(debit.locator(".details dd")).toContainText([
    "02.01.2025",
    "Sektion Musterstadt des Deutschen Alpenvereins (DAV) e. V.",
    "Lastschriften",
    "DE22100100100000012345",
    "PBNKDEFFXXX",
    "123456 - Beitrag 2025",
  ]);
});

test("an account's page shows its number and its IBAN, or that it has none", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);
  await expect(page.locator(".account-number")).toHaveText("Kontonummer: 1234.56.78903");
  await expect(page.locator(".account-iban")).toHaveText("IBAN: NO12 1234 5678 903");

  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  await expect(page.locator(".account-iban")).toHaveText("IBAN: DE11 1001 1001 2600 0000 01");
  await expect(page.locator(".account-number")).toHaveCount(0);

  // Statements of an account without a number wait to be filed: the page
  // says it has none.
  await page.goto(`/accounts/${ACCOUNTS.dnbSavings}`);
  await expect(page.locator(".account-number")).toHaveText("Keine Kontonummer");
  await expect(page.locator(".account-iban")).toHaveCount(0);
});
