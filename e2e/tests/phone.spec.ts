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

// US-72 at phone width: the header holds only the menu button and the name.
test("at phone width the header holds the menu button and the name, and the menu fits the screen", async ({ page }) => {
  await page.goto("/");
  const header = page.locator("header");
  await expect(header.getByRole("button", { name: "Menü" })).toBeVisible();
  await expect(header.getByRole("link", { name: "MyMoney" })).toBeVisible();
  await expect(header.getByRole("link", { name: "Einstellungen" })).toBeHidden();
  const buttonBox = (await header.getByRole("button", { name: "Menü" }).boundingBox())!;
  const nameBox = (await header.getByRole("link", { name: "MyMoney" }).boundingBox())!;
  // One line: the name beside the button, not below it.
  expect(nameBox.x).toBeGreaterThanOrEqual(buttonBox.x + buttonBox.width);
  expect(nameBox.y).toBeLessThan(buttonBox.y + buttonBox.height);

  await header.getByRole("button", { name: "Menü" }).tap();

  const settings = page.getByRole("link", { name: "Einstellungen" });
  await expect(settings).toBeVisible();
  const menu = (await page.locator("#menu").boundingBox())!;
  expect(menu.x).toBeGreaterThanOrEqual(0);
  expect(menu.x + menu.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});
