// US-41: a transaction's category is set with a few taps: the category on
// its line opens the picker, the payee's categories and the most used ones
// first, then the whole tree, searched in German and Norwegian alike; on
// the review list too, on the phone. Runs after the review (US-40), last,
// as it changes categories.
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const rows = ".transactions li.row";

/** The id of the oldest purchase at Rema of the history, on the current account. */
async function remaPurchase(page: Page): Promise<number> {
  const response = await page.request.get(`/api/accounts/${ACCOUNTS.dnbCurrent}/transactions?until=2020-01-02`);
  const transactions = await response.json();
  const row = transactions.rows.find((row: { payee: string | null }) => row.payee === "Rema 1000");
  if (!row) throw new Error("no purchase at Rema 1000 on 2.1.2020");
  return row.id;
}

test("the category on a line opens the picker, which sets it with one tap, found in either language", async ({
  page,
}) => {
  const id = await remaPurchase(page);
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}?at=${id}`);
  const purchase = page.locator(rows).first();
  await expect(purchase.locator(".line .category")).toHaveText("Haushalt › Lebensmittel");

  await purchase.locator(".line .category").click();
  const picker = purchase.locator(".category-picker");
  // The payee's category first; tapping the line's category opened no details.
  await expect(picker.locator(".category-quick button").first()).toHaveText("Haushalt › Lebensmittel");
  await expect(purchase.locator(".details")).toHaveCount(0);

  // Found by its Norwegian name, named in German.
  await picker.getByRole("searchbox").fill("husholdning");
  await expect(picker.locator(".category-tree button")).toHaveText(["Haushalt", "Haushalt › Lebensmittel"]);
  await picker.getByRole("button", { name: "Haushalt", exact: true }).click();
  await expect(picker).toHaveCount(0);
  await expect(purchase.locator(".line .category")).toHaveText("Haushalt");

  await page.reload();
  await expect(page.locator(rows).first().locator(".line .category")).toHaveText("Haushalt");

  // Cancelled, nothing changes.
  await page.locator(rows).first().locator(".line .category").click();
  await page.getByRole("button", { name: "Abbrechen" }).click();
  await expect(page.locator(".category-picker")).toHaveCount(0);
});

test("a transaction to review gets its category on the list, on the phone", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 915 });
  const toReview = async () => {
    const review = await (await page.request.get("/api/review")).json();
    return review.groups.reduce((sum: number, group: { rows: unknown[] }) => sum + group.rows.length, 0);
  };
  const before = await toReview();
  await page.goto("/review");

  const row = page.locator(".review .rows > li").first();
  await row.getByRole("button", { name: "Kategorie wählen" }).click();
  await expect(row.locator(".category-picker")).toBeVisible();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(412);

  await row.getByRole("searchbox").fill("lønn");
  await row.getByRole("button", { name: "Gehalt", exact: true }).click();
  await expect.poll(toReview).toBe(before - 1);
  await expect(page.locator(".review .category-picker")).toHaveCount(0);
});
