// US-40: the transactions to review, from the menu, grouped by payee (its
// line of the things to do is in to-file.spec.ts, which dismisses it); a
// group's proposal confirmed with one tap; a transaction leads to its row
// on its account; the account shows only the automatic categories when
// filtered. Runs after the payees (US-36, US-37), as it changes payees and
// categories of the statements uploaded; only setting categories (US-41)
// comes after it.
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const groups = ".review > li";

/** The id of the row of `amount` (in øre) on the list to review. */
async function rowOf(page: Page, amount: number): Promise<number> {
  const review = await (await page.request.get("/api/review")).json();
  for (const group of review.groups) {
    for (const row of group.rows) {
      if (row.amount === amount) return row.id;
    }
  }
  throw new Error(`no row of ${amount} to review`);
}

/** How many transactions are to review. */
async function toReview(page: Page): Promise<number> {
  const review = await (await page.request.get("/api/review")).json();
  return review.groups.reduce((sum: number, group: { rows: unknown[] }) => sum + group.rows.length, 0);
}

/** Sets the payee of the row `id` by hand (US-36). */
async function setPayee(page: Page, id: number, name: string) {
  const response = await page.request.put(`/api/rows/${id}/payee`, { data: { name } });
  expect(response.status()).toBe(200);
}

test("a group's proposal is confirmed with one tap, and then counts for the payee's next transaction", async ({
  page,
}) => {
  // The salary, from the payee whose only money in had a category:
  // proposed (US-39).
  await setPayee(page, await rowOf(page, 42_683_21), "Arbeitgeber AS");

  await page.goto("/review");
  await expect(page.locator("h1")).toHaveText("Zu prüfen");

  // The payee with the most transactions first.
  const counts = await page.locator(`${groups} .count`).allTextContents();
  const numbers = counts.map((count) => Number(count.split(" ")[0]));
  expect(numbers).toEqual([...numbers].sort((a, b) => b - a));
  const before = numbers.reduce((a, b) => a + b, 0);

  const employer = page.locator(groups).filter({ hasText: "Arbeitgeber AS" });
  await expect(employer.locator(".proposed")).toHaveText("vorgeschlagen: Gehalt");
  await employer.getByRole("button", { name: "Gehalt bestätigen (1)" }).click();
  await expect(employer).toHaveCount(0);
  expect(await toReview(page)).toBe(before - 1);

  // Twice the same category now: the payee's next money in is categorized
  // automatically (US-38), and is not to review.
  await setPayee(page, await rowOf(page, 529_00), "Arbeitgeber AS");
  expect(await toReview(page)).toBe(before - 2);
  await page.reload();
  await expect(employer).toHaveCount(0);

  // It is on its account, filtered.
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);
  await page.getByLabel("Nur automatische Kategorien").check();
  const rows = page.locator(".transactions li.row");
  await expect(rows).toHaveCount(1);
  await expect(rows.locator(".line .payee")).toHaveText("Arbeitgeber AS");
  await expect(rows.locator(".line")).toContainText("Gehalt");
});

test("a transaction leads to its row on its account, and the list fits the phone", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 915 });
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Zu prüfen" }).click();
  await expect(page).toHaveURL(/\/review$/);
  await expect(page.locator(groups).first()).toBeVisible();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(412);

  const telenor = page.locator(groups).filter({ hasText: "Telenor Norge AS" });
  await telenor.getByRole("link").first().click();
  await expect(page).toHaveURL(new RegExp(`/accounts/${ACCOUNTS.dnbCurrent}\\?at=\\d+$`));
  await expect(page.locator(".transactions li.row").first().locator(".line .payee")).toHaveText(
    "Telenor Norge AS",
  );
});
