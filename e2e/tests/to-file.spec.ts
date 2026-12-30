// US-19: what the uploads (upload.spec.ts, upload-progress.spec.ts) could not
// file waits in the list to file: DNB's bank document (letter.pdf), the
// savings account's statement (an account without a number in the ledger),
// DKB's two statements and DNB's first statement of a fixed-term account (no
// account has their numbers). Run after the uploads, these tests file or
// delete all of them, in order. The statements filed leave some missing
// (US-30) and transactions to review (US-40), whose lines the last tests
// dismiss, so the things to do are back to the backup's line for
// dismissing.spec.ts.
import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";
import { REPO } from "../server";

test.describe.configure({ mode: "serial" });

/** The card of the document uploaded as `file`. */
const card = (page: Page, file: string) =>
  page.locator(".document-to-file", { has: page.locator("h2", { hasText: file }) });

test("the things to do have a line with the number of documents to file, leading to the list", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  await expect(notifications.locator(".count")).toHaveText("4");
  await notifications.click();

  await page.locator("#things-to-do").getByRole("link", { name: "5 Dokumente abzulegen" }).click();

  await expect(page).toHaveURL(/\/to-file$/);
  await expect(page.locator("h1")).toHaveText("Abzulegende Dokumente");
  await expect(page.locator(".document-to-file")).toHaveCount(5);
  await expect(card(page, "dnb-savings.pdf").locator(".read")).toHaveText(
    "DNB · 1234.60.11112 · 01.01.2025–31.12.2025, kein Konto mit dieser Nummer",
  );
  await expect(card(page, "letter.pdf").locator(".read")).toHaveText("nicht erkannt");
});

test("a document opens as its PDF", async ({ page }) => {
  await page.goto("/to-file");
  const link = card(page, "letter.pdf").getByRole("link", { name: "PDF öffnen" });
  await expect(link).toHaveAttribute("target", "_blank");

  const response = await page.request.get((await link.getAttribute("href"))!);

  expect(response.status()).toBe(200);
  expect(response.headers()["content-type"]).toBe("application/pdf");
  expect((await response.body()).subarray(0, 5).toString()).toBe("%PDF-");
});

test("a document the app did not recognize is filed by hand and leaves the list", async ({ page }) => {
  await page.goto("/to-file");
  const document = card(page, "letter.pdf");

  await document.getByLabel("Bank", { exact: true }).selectOption("DNB");
  await document.getByLabel("Konto", { exact: true }).selectOption("DNB brukskonto");
  await document.getByLabel("Art", { exact: true }).selectOption({ label: "Bankdokument" });
  // A bank document's type, as the app names those it recognizes (US-21).
  await document.getByLabel("Dokumentart").selectOption({ label: "Brief" });
  await document.getByLabel("Datum").fill("2025-02-20");
  await document.getByRole("button", { name: "Ablegen" }).click();

  await expect(document).toHaveCount(0);
  await expect(page.locator(".document-to-file")).toHaveCount(4);
});

test("a statement of an account without a number is filed under it, which takes the number", async ({ page }) => {
  await page.goto("/to-file");
  const savings = card(page, "dnb-savings.pdf");

  await savings.getByLabel("Unter einem vorhandenen Konto, das diese Nummer bekommt").check();
  await savings.getByLabel("Konto", { exact: true }).selectOption({ label: "DNB sparekonto (DNB)" });
  await savings.getByRole("button", { name: "Ablegen" }).click();

  await expect(savings).toHaveCount(0);
  await page.goto(`/accounts/${ACCOUNTS.dnbSavings}`);
  await expect(page.locator(".account-number")).toHaveText("Kontonummer: 1234.60.11112");
});

test("a statement no account has proposes one, filed under it with one tap, its other statements with it", async ({ page }) => {
  await page.goto("/to-file");
  const dkb = card(page, "dkb-new.pdf");

  // Filled in from the statement, and chosen.
  await expect(dkb.getByLabel("Unter einem neuen Konto")).toBeChecked();
  await expect(dkb.getByLabel("Name des neuen Kontos")).toHaveValue("DKB Girokonto");
  await expect(dkb.getByLabel("IBAN")).toHaveValue("DE22 1203 0000 1012 3456 78");
  await expect(dkb.getByLabel("Anfangssaldo")).toHaveValue("1.000,00");
  await dkb.getByRole("button", { name: "Ablegen" }).click();

  // Both of DKB's statements are filed under it.
  await expect(page.locator(".document-to-file")).toHaveCount(1);
  await expect(card(page, "dnb-first.pdf")).toHaveCount(1);
  await page.goto("/");
  const account = page.locator(".accounts li", { hasText: "DKB Girokonto" });
  await expect(account.locator(".amount")).toHaveText("1.000,00 EUR");
});

test("a document uploaded by mistake is deleted, and nothing is left to file", async ({ page }) => {
  await page.goto("/to-file");
  page.once("dialog", (dialog) => dialog.accept());

  await card(page, "dnb-first.pdf").getByRole("button", { name: "Löschen" }).click();

  await expect(page.getByText("Nichts abzulegen.")).toBeVisible();
  await page.reload();
  await expect(page.locator("header .notifications .count")).toHaveText("3");
});

// US-90: several documents ticked and filed together, each dated by its
// file's name; then taken back out and deleted, so the archive is as the
// tests after expect it.
test("documents ticked together are filed under one bank, each dated by its name", async ({ page }) => {
  const card = readFileSync(path.join(REPO, "testdata", "documents", "dkb-credit-card.pdf"));
  const another = (n: number) => {
    const bytes = Buffer.from(card);
    bytes[bytes.indexOf("Mustermann")] = 0x30 + n;
    return bytes;
  };
  const named = [
    "Kreditkartenabrechnung_4748xxxxxxxx1234_per_2016_09_22.pdf",
    "Kreditkartenabrechnung_4748________1234_per_22_10_2016.pdf",
    "Kreditkartenabrechnung.pdf",
  ];
  await page.goto("/upload");
  await page.getByLabel("PDFs oder Zips auswählen").setInputFiles(
    named.map((name, n) => ({ name, mimeType: "application/pdf", buffer: another(n + 1) })),
  );
  await expect(page.locator(".upload-lines li")).toHaveCount(3);
  await page.goto("/to-file");
  await expect(page.locator(".document-to-file")).toHaveCount(3);

  await page.getByLabel("Alle auswählen").check();
  const together = page.locator("form.file-many");
  await expect(together.locator("h2")).toHaveText("3 ausgewählte Dokumente ablegen");
  await together.getByLabel("Bank", { exact: true }).selectOption("DKB");
  await together.getByLabel("Art", { exact: true }).selectOption({ label: "Kontoauszug" });
  await together.getByRole("button", { name: "Ablegen" }).click();

  await expect(page.getByRole("status")).toHaveText(
    "Nicht abgelegt, da ihr Dateiname kein Datum hat: Kreditkartenabrechnung.pdf",
  );
  await expect(page.locator(".document-to-file h2")).toHaveText(["Kreditkartenabrechnung.pdf"]);
  const archived = await (await page.request.get("/api/archive")).json();
  const dkb = archived.banks.find((bank: { name: string }) => bank.name === "DKB");

  // Back out, as if never uploaded.
  const ends = dkb.documents.map((entry: { kind: { statement?: { end: string } } }) => entry.kind.statement?.end);
  expect(ends).toEqual(["2016-10-22", "2016-09-22"]);
  for (const entry of dkb.documents) {
    expect((await page.request.delete(`/api/documents/${entry.id}/filing`)).status()).toBe(204);
  }
  const left = await (await page.request.get("/api/documents/to-file")).json();
  for (const document of left.documents) {
    expect((await page.request.delete(`/api/documents/${document.id}`)).status()).toBe(204);
  }
  await page.goto("/to-file");
  await expect(page.getByText("Nichts abzulegen.")).toBeVisible();
});

test("the things to do have a line with the statements missing, leading to their list", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  await notifications.click();

  await page
    .locator("#things-to-do")
    .getByRole("link", { name: /^\d+ Kontoauszüge fehlen wahrscheinlich$/ })
    .click();

  await expect(page).toHaveURL(/\/missing$/);
  await expect(page.locator("h1")).toHaveText("Fehlende Kontoauszüge");
  // January's statement is the current account's only one: monthly, so
  // overdue from February on.
  const current = page.locator(".missing li", { hasText: "DNB · DNB brukskonto" });
  await expect(current.locator("p")).toHaveText(/^keiner seit 01\.02\.2025 · \d+ Kontoauszüge$/);

  await current.getByRole("link").click();
  await expect(page).toHaveURL(new RegExp(`/archive\\?account=${ACCOUNTS.dnbCurrent}$`));

  await notifications.click();
  const line = page.locator("#things-to-do li", { hasText: "fehlen wahrscheinlich" });
  await line.getByRole("button", { name: "Ausblenden" }).click();
  await expect(notifications.locator(".count")).toHaveText("2");
});

test("the things to do have a line with the transactions to review, leading to their list", async ({ page }) => {
  await page.goto("/");
  const notifications = page.getByRole("button", { name: "Zu erledigen" });
  await notifications.click();
  const review = await (await page.request.get("/api/review")).json();
  const transactions = review.groups.reduce(
    (sum: number, group: { rows: unknown[] }) => sum + group.rows.length,
    0,
  );
  expect(transactions).toBeGreaterThan(1);

  await page
    .locator("#things-to-do")
    .getByRole("link", { name: `${transactions} Buchungen zu prüfen` })
    .click();

  await expect(page).toHaveURL(/\/review$/);
  await expect(page.locator("h1")).toHaveText("Zu prüfen");

  await notifications.click();
  const line = page.locator("#things-to-do li", { hasText: "zu prüfen" });
  await line.getByRole("button", { name: "Ausblenden" }).click();
  await expect(notifications.locator(".count")).toHaveText("1");
});
