// US-37: the payee screen, from the menu, lists the payees with their number
// of transactions; one is renamed, history included, and merged into
// another, also at phone width; one is marked as generic (US-83) and the
// mark taken back. Runs last with the payees (US-36), as it changes them.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const payees = ".payees > li";

test("a payee from KMyMoney is renamed and merged into another", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Empfänger" }).click();
  await expect(page).toHaveURL(/\/payees$/);
  await expect(page.getByRole("heading", { name: "Empfänger" })).toBeVisible();

  const filter = page.getByLabel("Empfänger suchen");
  await filter.fill("kiwi");
  const kiwi = page.locator(payees).filter({ hasText: "Kiwi" });
  await expect(page.locator(payees)).toHaveCount(1);
  await expect(kiwi.locator(".count")).toHaveText("1 Buchung");

  // Not to another's name: that is a merge.
  await kiwi.getByRole("button", { name: "Umbenennen" }).click();
  await kiwi.getByLabel("Umbenennen").fill("rema 1000");
  await kiwi.getByRole("button", { name: "Speichern" }).click();
  await expect(kiwi.getByRole("alert")).toContainText("gibt es schon");

  await kiwi.getByLabel("Umbenennen").fill("Kiwi Majorstuen");
  await kiwi.getByRole("button", { name: "Speichern" }).click();
  await expect(page.locator(payees).locator(".name")).toHaveText(["Kiwi Majorstuen"]);

  // The history's transaction carries the new name.
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);
  await page.getByPlaceholder("Empfänger, Buchungstext oder Betrag").fill("kiwi");
  await expect(page.locator(".transactions li.row .line .payee")).toHaveText(["Kiwi Majorstuen"]);

  // At phone width, merged into Rema 1000.
  await page.setViewportSize({ width: 412, height: 915 });
  await page.goto("/payees");
  await page.getByLabel("Empfänger suchen").fill("kiwi");
  const renamed = page.locator(payees).filter({ hasText: "Kiwi Majorstuen" });
  await renamed.getByRole("button", { name: "Zusammenführen" }).click();
  await renamed.getByLabel("Zusammenführen mit").fill("REMA 1000");
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(412);
  await renamed.getByRole("button", { name: "Zusammenführen" }).click();

  await expect(page.locator(payees)).toHaveCount(0);
  await page.getByLabel("Empfänger suchen").fill("rema");
  const rema = page.locator(payees).filter({ has: page.getByText("Rema 1000", { exact: true }) });
  await expect(rema.locator(".count")).toHaveText("121 Buchungen");
});

test("a payee is marked as generic, then no longer merged, and the mark taken back", async ({ page }) => {
  await page.goto("/payees");
  await page.getByLabel("Empfänger suchen").fill("arbeitgeber");
  const payee = page.locator(payees).filter({ hasText: "Arbeitgeber AS" });
  await expect(payee.locator(".generic")).toHaveCount(0);

  await payee.getByRole("button", { name: "Als Sammelempfänger markieren" }).click();
  await expect(payee.locator(".generic")).toHaveText("Sammelempfänger");
  await expect(payee.getByRole("button", { name: "Zusammenführen" })).toHaveCount(0);

  await payee.getByRole("button", { name: "Kein Sammelempfänger" }).click();
  await expect(payee.locator(".generic")).toHaveCount(0);
  await expect(payee.getByRole("button", { name: "Zusammenführen" })).toBeVisible();
  await expect(payee.getByRole("button", { name: "Als Sammelempfänger markieren" })).toBeVisible();
});
