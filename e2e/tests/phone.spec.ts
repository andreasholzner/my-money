// US-16 at phone width: each transaction in two lines.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

test("at phone width each transaction takes two lines", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);
  const line = page.locator(".transactions li.row").nth(1).locator(".line");
  await expect(line.locator(".payee")).toHaveText("Rema 1000");

  const box = async (part: string) => (await line.locator(part).boundingBox())!;
  const [date, payee, amount, category, balance] = await Promise.all(
    [".date", ".payee", ".amount", ".category", ".balance"].map(box),
  );
  // Date, payee and amount on the first line; category and balance below.
  expect(Math.abs(payee.y - date.y)).toBeLessThan(4);
  expect(Math.abs(amount.y - date.y)).toBeLessThan(4);
  expect(category.y).toBeGreaterThan(date.y + date.height - 1);
  expect(Math.abs(balance.y - category.y)).toBeLessThan(4);
  // Nothing wider than the screen.
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});
