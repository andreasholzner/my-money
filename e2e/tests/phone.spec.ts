// US-16 at phone width: each transaction in two lines.
import { expect, type Locator, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const current = `/accounts/${ACCOUNTS.dnbCurrent}`;
const rows = ".transactions li.row";
const search = "Empfänger, Buchungstext oder Betrag";
// US-73: only transactions with more to show open, and carry a sign.
const opens = async (line: Locator) =>
  line.evaluate((element) => getComputedStyle(element, "::after").content !== "none");

test("at phone width each transaction takes two lines", async ({ page }) => {
  await page.goto(current);
  const line = page.locator(rows).nth(1).locator(".line");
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

// US-74: at phone width the line stays as it is, without the statement text,
// and a split shows the number of its parts.
test("at phone width the line leaves out the statement text and a split's categories", async ({ page }) => {
  await page.goto(current);
  await page.getByPlaceholder(search).fill("kiwi");
  await expect(page.locator(rows)).toHaveCount(1);
  const split = page.locator(rows).first();

  await expect(split.locator(".category")).toHaveText("2 Teile");
  await expect(split.locator(".line .text")).toHaveCount(0);
});

test("at phone width tapping a transaction opens its statement text and its splits", async ({ page }) => {
  await page.goto(current);
  await page.getByPlaceholder(search).fill("kiwi");
  await expect(page.locator(rows)).toHaveCount(1);
  const split = page.locator(rows).first();

  expect(await opens(split.locator(".line"))).toBe(true);
  await split.locator(".line").tap();

  const details = split.locator(".details");
  await expect(details.locator(".statement-text")).toHaveText("KIWI MAJORSTUEN");
  await expect(details.locator(".splits li")).toHaveText([
    "Haushalt › Lebensmittel -200,00 NOK",
    "Haushalt -100,00 NOK",
  ]);
  await split.locator(".line").tap();
  await expect(details).toHaveCount(0);
});

test("at phone width a purchase opens for its statement text, but not for its one category", async ({ page }) => {
  await page.goto(current);
  const purchase = page.locator(rows).nth(1);
  await expect(purchase.locator(".payee")).toHaveText("Rema 1000");

  expect(await opens(purchase.locator(".line"))).toBe(true);
  // Its category is the button that sets it (US-41): the rest of the line
  // opens it.
  await purchase.locator(".line .payee").tap();
  await expect(purchase.locator(".details .statement-text")).toHaveText("REMA 1000 OSLO");
  await expect(purchase.locator(".details .splits")).toHaveCount(0);
});

// US-11 at phone width: the notifications fit the header and the screen.
test("at phone width the notifications sit in the header and their panel fits the screen", async ({ page }) => {
  await page.goto("/");
  const header = page.locator("header");
  const notifications = header.getByRole("button", { name: "Zu erledigen" });
  await expect(notifications.locator(".count")).toHaveText("1");
  const name = (await header.getByRole("link", { name: "MyMoney" }).boundingBox())!;
  const bell = (await notifications.boundingBox())!;
  expect(bell.y).toBeLessThan(name.y + name.height);
  expect(bell.x + bell.width).toBeLessThanOrEqual(page.viewportSize()!.width);

  await notifications.tap();

  const panel = (await page.locator("#things-to-do").boundingBox())!;
  expect(panel.x).toBeGreaterThanOrEqual(0);
  expect(panel.x + panel.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

// US-72 at phone width: the header holds the menu button and the name, and
// the notifications (US-11).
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

// US-50 at phone width: the report fits the screen.
test("at phone width the report fits the screen, its totals one below the other", async ({ page }) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  for (let year = new Date().getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await expect(page.locator(".period-name")).toHaveText("2020");
  await page.locator(".report-side.spending summary").first().click();
  await expect(page.locator(".report-side.spending .line:visible")).toHaveCount(3);

  const [income, spending] = await Promise.all(
    [0, 1].map(async (i) => (await page.locator(".report-totals > div").nth(i).boundingBox())!),
  );
  expect(spending.y).toBeGreaterThan(income.y + income.height - 1);
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

// US-51 at phone width: the transactions behind a total, each in two lines.
test("at phone width the transactions behind a total fit the screen, each in two lines", async ({ page }) => {
  await page.goto("/reports/spending");
  await page.getByRole("button", { name: "Jahr" }).click();
  for (let year = new Date().getFullYear(); year > 2020; year--) {
    await page.getByRole("button", { name: "Zurück" }).click();
  }
  await expect(page.locator(".period-name")).toHaveText("2020");
  await page.getByRole("button", { name: "Buchungen: Haushalt", exact: true }).click();
  const line = page.locator(".report-lines > li").first();
  await expect(line.locator(".payee")).toHaveText("Rema 1000");

  const box = async (part: string) => (await line.locator(part).boundingBox())!;
  const [date, payee, amount, account, category] = await Promise.all(
    [".date", ".payee", ".to-row .amount >> nth=0", ".account", ".category"].map(box),
  );
  // Date, payee and amount on the first line; the account and the
  // category below.
  expect(Math.abs(payee.y - date.y)).toBeLessThan(4);
  expect(Math.abs(amount.y - date.y)).toBeLessThan(4);
  expect(account.y).toBeGreaterThan(date.y + date.height - 1);
  expect(category.y).toBeLessThan(account.y + account.height);
  expect(category.y + category.height).toBeGreaterThan(account.y);
  // In kroner, the amount in the reporting currency is the same again.
  await expect(line.locator(".converted")).toBeHidden();
  await line.locator(".category").click();
  await expect(line.locator(".category-picker")).toBeVisible();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

// US-52 at phone width: the chart fits the screen, the table scrolls sideways.
test("at phone width the trends fit the screen and their table scrolls sideways", async ({ page }) => {
  await page.clock.setFixedTime(new Date("2020-03-15T12:00:00"));
  await page.goto("/reports/trends");
  const add = page.getByLabel("Kategorie hinzufügen …");
  await add.selectOption({ label: "Haushalt" });
  await add.selectOption({ label: "   Lebensmittel" });
  await add.selectOption({ label: "Gehalt" });
  await expect(page.locator(".trend-chart .trend")).toHaveCount(3);

  const width = page.viewportSize()!.width;
  const chart = (await page.locator(".trend-chart svg").boundingBox())!;
  expect(chart.width).toBeLessThanOrEqual(width);
  const table = page.locator(".trend-table");
  const scroll = await table.evaluate((element) => [element.scrollWidth, element.clientWidth]);
  expect(scroll[0]).toBeGreaterThan(scroll[1]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);

  // A tap on the chart shows the month, its amounts opening the transactions.
  await page.locator(".trend-chart .hit").last().tap();
  await expect(page.locator(".trend-readout h2")).toHaveText("März 2020 (noch nicht abgeschlossen)");
});

// US-61: at phone width a security shows its name, value and total gain,
// and a tap opens the rest.
test("at phone width a security shows its value and total gain and opens to the rest", async ({
  page,
}) => {
  await page.goto("/securities");
  const held = page.locator("table.securities tbody tr.security").first();
  await expect(held.locator("th, td")).toHaveText(["Weltfonds", "1.200,00 EUR", "225,00 EUR"]);

  await held.tap();

  const details = page.locator(".security-details");
  await expect(details.locator(".units")).toHaveText("10");
  await expect(details.locator(".price")).toHaveText("120,00 EUR 31.12.2024, aus KMyMoney");
  await held.tap();
  await expect(details).toHaveCount(0);
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

// US-60: on the phone an opened security leads to its page.
test("at phone width an opened security leads to its page", async ({ page }) => {
  await page.goto("/securities");
  await page.locator("table.securities tbody tr.security").first().tap();

  await page.getByRole("link", { name: "Wertpapier öffnen" }).tap();

  await expect(page.locator("h1")).toHaveText("Weltfonds");
  await expect(page.locator(".security-price")).toHaveText("120,00 EUR 31.12.2024, aus KMyMoney");
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
});
