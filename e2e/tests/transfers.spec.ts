// US-47: two transactions joined into a transfer by hand from a
// transaction's details, and the transfer undone; a transaction in the
// review list set to a transfer to another account instead of a category;
// the list of proposed transfers, empty with the statements uploaded; the
// list of open transfers (US-48). Runs
// last, as it changes transfers and categories.
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const rows = ".transactions li.row";

/** The id of the row of `amount` (in minor units) on `account` from 2025. */
async function rowOf(page: Page, account: number, amount: number): Promise<number> {
  const response = await page.request.get(`/api/accounts/${account}/transactions`);
  const row = (await response.json()).rows.find(
    (row: { amount: number; date: string }) => row.amount === amount && row.date >= "2025-01-01",
  );
  if (!row) throw new Error(`no row of ${amount} on ${account}`);
  return row.id;
}

/** The ids of the rows to review. */
async function toReview(page: Page): Promise<number[]> {
  const review = await (await page.request.get("/api/review")).json();
  return review.groups.flatMap((group: { rows: { id: number }[] }) => group.rows.map((row) => row.id));
}

test("two transactions are joined into a transfer by hand, and the transfer undone", async ({ page }) => {
  const out = await rowOf(page, ACCOUNTS.dnbCurrent, -10_000_00);
  const into = await rowOf(page, ACCOUNTS.n26, 1_500_00);
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}?at=${out}`);
  const row = page.locator(rows).first();
  await row.locator(".line").click();
  await row.getByRole("button", { name: "Mit einer Buchung zur Umbuchung verbinden" }).click();
  const candidate = row.locator(".join-form .candidates li").filter({ hasText: "N26 Konto" }).first();
  await expect(candidate).toContainText("1.500,00");
  await candidate.getByRole("button", { name: "Bestätigen" }).click();

  const joined = page.locator(rows).first();
  await expect(joined.locator(".line .category")).toHaveText("⇄ N26 Konto");
  expect(await toReview(page)).not.toContain(out);

  await joined.locator(".line").click();
  await joined.getByRole("button", { name: "Umbuchung aufheben" }).click();
  await expect(page.locator(rows).first().locator(".line .category")).not.toContainText("⇄");
  const reviewed = await toReview(page);
  expect(reviewed).toContain(out);
  expect(reviewed).toContain(into);
});

test("a transaction to review is set to a transfer to another account", async ({ page }) => {
  const out = await rowOf(page, ACCOUNTS.dnbCurrent, -15_000_00);
  expect(await toReview(page)).toContain(out);
  await page.goto("/review");
  const row = page.locator(".review .rows > li").filter({ has: page.locator(`a[href$="at=${out}"]`) });
  await row.getByRole("button", { name: "Umbuchung auf …" }).click();
  await row.getByLabel("Umbuchung auf …").selectOption({ label: "DNB sparekonto" });
  await expect(page.locator(`.review a[href$="at=${out}"]`)).toHaveCount(0);

  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}?at=${out}`);
  await expect(page.locator(rows).first().locator(".line .category")).toHaveText(
    "⇄ DNB sparekonto · Gegenbuchung fehlt",
  );

  // Open until the savings account's statement brings its other leg (US-48).
  await page.goto("/transfers/open");
  await expect(page.locator("h1")).toHaveText("Offene Umbuchungen");
  const open = page.locator(".open-transfers > li").filter({ has: page.locator(`a[href$="at=${out}"]`) });
  await expect(open.locator(".other-leg")).toHaveText("⇄ Gegenbuchung auf DNB sparekonto · älter als zwei Wochen");
});

test("the list of proposed transfers says when there is none", async ({ page }) => {
  await page.goto("/transfers");
  await expect(page.locator("h1")).toHaveText("Vorgeschlagene Umbuchungen");
  await expect(page.getByText("Keine Umbuchung vorgeschlagen.")).toBeVisible();
});
