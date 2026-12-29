// US-16: each account's transactions, newest first, loading more as the
// list is scrolled; a month or a year to jump to; a search within the
// account; each transaction's details on a tap. At desktop width; the phone's
// line, and what its details show, are in phone.spec.ts.
import { expect, test } from "@playwright/test";
import { ACCOUNTS, DAILY_PURCHASES } from "../fixture";

const current = `/accounts/${ACCOUNTS.dnbCurrent}`;
const rows = ".transactions li.row";

test("the transactions come newest first with date, payee, amount, category and running balance", async ({
  page,
}) => {
  await page.goto(current);

  await expect(page.locator("h1")).toHaveText("DNB brukskonto");
  await expect(page.locator(".account-balance")).toHaveText("Saldo: 43.450,00 NOK");
  const first = page.locator(rows).nth(0).locator(".line");
  await expect(first.locator(".date")).toHaveText("02.05.2020");
  await expect(first.locator(".amount")).toHaveText("5.750,00");
  await expect(first.locator(".category")).toHaveText("⇄ N26 Konto");
  await expect(first.locator(".balance")).toHaveText("43.450,00");
  const second = page.locator(rows).nth(1).locator(".line");
  await expect(second).toHaveText(
    /30\.04\.2020\s*Rema 1000\s*REMA 1000 OSLO\s*-100,00\s*Haushalt › Lebensmittel\s*37\.700,00/,
  );
});

test("the list loads more as it is scrolled, down to the first transaction", async ({ page }) => {
  await page.goto(current);
  await expect(page.locator(rows)).toHaveCount(50);

  // The salary, the purchases, a split purchase and a transfer.
  const all = DAILY_PURCHASES + 3;
  for (let i = 0; i < 5 && (await page.locator(rows).count()) < all; i++) {
    await page.locator(rows).last().scrollIntoViewIfNeeded();
    await page.mouse.wheel(0, 10_000);
    await page.waitForTimeout(300);
  }

  await expect(page.locator(rows)).toHaveCount(all);
  const last = page.locator(rows).last().locator(".line");
  await expect(last.locator(".date")).toHaveText("01.01.2020");
  await expect(last.locator(".payee")).toHaveText("Arbeitgeber AS");
  await expect(last.locator(".balance")).toHaveText("50.000,00");
});

test("a month or a year can be chosen, and the list jumps there", async ({ page }) => {
  await page.goto(current);
  await expect(page.locator(rows)).toHaveCount(50);

  await page.getByLabel("Jahr").selectOption("2020");
  await page.getByLabel("Monat").selectOption({ label: "März" });

  const first = page.locator(rows).first().locator(".line");
  await expect(first.locator(".date")).toHaveText("31.03.2020");
  await expect(first.locator(".balance")).toHaveText("40.700,00");

  await page.getByLabel("Monat").selectOption({ label: "ganzes Jahr" });
  await expect(first.locator(".date")).toHaveText("02.05.2020");
});

test("a search within the account lists only what it finds, each with the running balance", async ({
  page,
}) => {
  await page.goto(current);
  await expect(page.locator(rows)).toHaveCount(50);

  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("kiwi");
  await expect(page.locator(rows)).toHaveCount(1);
  await expect(page.locator(rows).first().locator(".balance")).toHaveText("45.200,00");
  await expect(page.locator(rows).first().locator(".category")).toHaveText("Haushalt › Lebensmittel, Haushalt");

  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("5.750,00");
  await expect(page.locator(rows)).toHaveCount(1);
  await expect(page.locator(rows).first().locator(".date")).toHaveText("02.05.2020");

  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("Lotto");
  await expect(page.locator(rows)).toHaveCount(0);
  await expect(page.getByText("Nichts gefunden.")).toBeVisible();
});

test("a transfer leads to the same transfer on the other account, with both amounts in its details", async ({
  page,
}) => {
  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  const transfer = page.locator(rows).first();
  await expect(transfer.locator(".amount")).toHaveText("-500,00");
  await transfer.locator(".line .date").click();
  await expect(transfer.locator(".details .other-side")).toHaveText("Gegenseite: 5.750,00 NOK");

  await transfer.getByRole("link", { name: "⇄ DNB brukskonto" }).click();

  await expect(page).toHaveURL(new RegExp(`/accounts/${ACCOUNTS.dnbCurrent}\\?at=\\d+`));
  await expect(page.locator("h1")).toHaveText("DNB brukskonto");
  const there = page.locator(rows).first();
  await expect(there).toHaveClass(/chosen/);
  await expect(there.locator(".amount")).toHaveText("5.750,00");
  await expect(there.locator(".line .text")).toHaveText("Overføring fra N26");
  await there.locator(".line .date").click();
  await expect(there.locator(".details .other-side")).toHaveText("Gegenseite: -500,00 EUR");
  // The statement text is on the line already.
  await expect(there.locator(".details .statement-text")).toHaveCount(0);
});

// US-73: only transactions with more to show open, and carry a sign.
const opens = async (line: import("@playwright/test").Locator) =>
  line.evaluate((element) => getComputedStyle(element, "::after").content !== "none");

test("a transaction whose details add nothing carries no sign and does not open", async ({ page }) => {
  await page.goto(current);
  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("Arbeitgeber");
  await expect(page.locator(rows)).toHaveCount(1);
  const salary = page.locator(rows).first();
  await expect(salary.locator(".category")).toHaveText("Gehalt");

  expect(await opens(salary.locator(".line"))).toBe(false);
  await expect(salary.locator(".line")).not.toHaveAttribute("role", "button");
  await salary.locator(".line").click();
  await expect(salary.locator(".details")).toHaveCount(0);
});

// US-74: the desktop's line shows the statement text and a split's
// categories, so only what it still leaves out opens.
test("on the desktop the line shows the statement text, and the transaction no longer opens for it", async ({
  page,
}) => {
  await page.goto(current);
  const purchase = page.locator(rows).nth(1);
  await expect(purchase.locator(".payee")).toHaveText("Rema 1000");
  await expect(purchase.locator(".line .text")).toHaveText("REMA 1000 OSLO");

  expect(await opens(purchase.locator(".line"))).toBe(false);
  await purchase.locator(".line").click();
  await expect(purchase.locator(".details")).toHaveCount(0);
});

test("on the desktop a split shows its categories on the line and opens for their amounts", async ({ page }) => {
  await page.goto(current);
  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("kiwi");
  await expect(page.locator(rows)).toHaveCount(1);
  const split = page.locator(rows).first();

  await expect(split.locator(".line .text")).toHaveText("KIWI MAJORSTUEN");
  await expect(split.locator(".line .category")).toHaveText("Haushalt › Lebensmittel, Haushalt");
  expect(await opens(split.locator(".line"))).toBe(true);
  await split.locator(".line").click();
  await expect(split.locator(".details .splits li")).toHaveText([
    "Haushalt › Lebensmittel -200,00 NOK",
    "Haushalt -100,00 NOK",
  ]);
  await expect(split.locator(".details .statement-text")).toHaveCount(0);
});

test("on the desktop a transfer between currencies still opens, for the other amount", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  const transfer = page.locator(rows).first();
  await expect(transfer.locator(".line .text")).toHaveText("Überweisung an DNB");

  expect(await opens(transfer.locator(".line"))).toBe(true);
  await transfer.locator(".line .date").click();
  await expect(transfer.locator(".details .other-side")).toHaveText("Gegenseite: 5.750,00 NOK");
  await expect(transfer.locator(".details .statement-text")).toHaveCount(0);
});

test("on the desktop the transactions use more of the screen's width than the rest of the app", async ({ page }) => {
  await page.goto(current);
  const list = (await page.locator(".transactions").boundingBox())!;
  // Wider than the 48rem of the other screens.
  expect(list.width).toBeGreaterThan(48 * 16);
});

test("just wider than a phone the wide line still fits the screen", async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 800 });
  await page.goto(current);
  await expect(page.locator(rows).nth(1).locator(".line .text")).toHaveText("REMA 1000 OSLO");

  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(700);
});

test("a reload shows the same account", async ({ page }) => {
  await page.goto(current);
  await expect(page.locator("h1")).toHaveText("DNB brukskonto");

  await page.reload();

  await expect(page.locator("h1")).toHaveText("DNB brukskonto");
  await expect(page.locator(rows)).toHaveCount(50);
});

// US-80: an account whose statements are not imported is marked on its page.
// US-82: any account, marked or not, has its closing date there.
test("an account is marked on its page as one whose statements are not imported", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.oldSavings}`);
  const marked = page.getByLabel("Kontoauszüge werden nicht importiert");
  await expect(marked).not.toBeChecked();
  await expect(page.getByLabel("Aufgelöst am")).toBeVisible();

  await marked.check();

  await expect(marked).toBeChecked();
  await expect(page.locator(".without-statements .explained").first()).toContainText(
    "Umbuchungen von und zu diesem Konto",
  );
  await expect(page.getByLabel("Aufgelöst am")).toBeVisible();

  await marked.uncheck();
  await expect(marked).not.toBeChecked();
  await expect(page.locator(".without-statements .explained")).toHaveCount(0);
  await expect(page.getByLabel("Aufgelöst am")).toBeVisible();
});
