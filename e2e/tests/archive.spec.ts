// US-20: the statement archive, as the uploads (upload.spec.ts,
// upload-progress.spec.ts) and the filing (to-file.spec.ts) left it: DNB's
// current account with its January statement and the letter filed by hand,
// DNB's savings account with its statement of the year, N26's January
// statement and its statement of fees (US-21), and DKB's two statements under the account made for them. Run
// after the filing; it changes nothing.
import { devices, expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

/** The folded group of the account `name` in the archive. */
const account = (page: Page, name: string) =>
  page.locator(".archive-account", { has: page.locator("summary .name", { hasText: name }) });

test("the menu leads to the archive, by bank and then by account, each newest first", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Menü" }).click();
  await page.getByRole("link", { name: "Archiv" }).click();

  await expect(page).toHaveURL(/\/archive(\?account=)?$/);
  await expect(page.locator("h1")).toHaveText("Archiv");
  await expect(page.locator(".archive-bank h2")).toHaveText(["DKB", "DNB", "N26"]);
  await expect(page.locator(".archive-bank").nth(1).locator("summary .name")).toHaveText([
    "DNB brukskonto",
    "DNB sparekonto",
  ]);
  const dkb = account(page, "DKB Girokonto");
  await expect(dkb.locator(".count")).toHaveText("2 Dokumente");

  // A sign in front of each account's name says it opens, and turns once
  // open.
  const current = account(page, "DNB brukskonto");
  const sign = (state: string) =>
    current.locator("summary").evaluate(
      (summary, state) => getComputedStyle(summary, "::before")[state as "content" | "transform"],
      state,
    );
  expect(await sign("content")).toBe('"›"');
  const closed = await sign("transform");
  await expect(current.locator(".archive-documents")).toBeHidden();
  await current.locator("summary").click();
  expect(await sign("transform")).not.toBe(closed);
  await expect(current.locator(".archive-documents li")).toHaveText([
    "Brief 20.02.2025",
    "Kontoauszug 01.01.2025–31.01.2025",
  ]);
});

test("a document opens with how it is filed and who filed it, and as its PDF", async ({ page }) => {
  await page.goto("/archive");
  const current = account(page, "DNB brukskonto");
  await current.locator("summary").click();

  await current.getByRole("link", { name: "Brief 20.02.2025" }).click();

  await expect(page).toHaveURL(/\/archive\/\d+$/);
  await expect(page.locator("h1")).toHaveText("Brief 20.02.2025");
  await expect(page.locator(".filed-under")).toHaveText("Abgelegt unter: DNB · DNB brukskonto");
  await expect(page.locator(".filed-by")).toHaveText("Von Hand abgelegt.");
  await expect(page.locator(".uploaded")).toContainText("Hochgeladen als letter.pdf");
  const link = page.getByRole("link", { name: "PDF öffnen" });
  await expect(link).toHaveAttribute("target", "_blank");
  const response = await page.request.get((await link.getAttribute("href"))!);
  expect(response.headers()["content-type"]).toBe("application/pdf");
  expect(response.headers()["content-disposition"]).toBe('inline; filename="2025-02-20_letter.pdf"');
  expect((await response.body()).subarray(0, 5).toString()).toBe("%PDF-");

  // Back to the account's documents.
  await page.getByRole("link", { name: "Zum Archiv" }).click();
  await expect(page).toHaveURL(new RegExp(`/archive\\?account=${ACCOUNTS.dnbCurrent}$`));
  await current.getByRole("link", { name: "Kontoauszug 01.01.2025–31.01.2025" }).click();
  await expect(page.locator(".filed-by")).toHaveText("Von der App erkannt und abgelegt.");
});

test("an account's page leads to its documents in the archive", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.n26}`);

  await page.getByRole("link", { name: "Dokumente im Archiv" }).click();

  await expect(page).toHaveURL(new RegExp(`/archive\\?account=${ACCOUNTS.n26}$`));
  await expect(account(page, "N26 Konto").locator(".archive-documents li")).toHaveText([
    "Entgeltaufstellung 17.03.2025",
    "Kontoauszug 01.01.2025–31.01.2025",
  ]);
  await expect(account(page, "DNB brukskonto").locator(".archive-documents")).toBeHidden();

  // An account without documents says so.
  await page.goto(`/accounts/${ACCOUNTS.cash}`);
  await page.getByRole("link", { name: "Dokumente im Archiv" }).click();
  await expect(page.locator(".no-documents")).toHaveText("Dieses Konto hat keine Dokumente im Archiv.");
});

test.describe("on the phone", () => {
  const { defaultBrowserType: _, ...pixel } = devices["Pixel 7"];
  test.use(pixel);

  test("a document shows how it is filed and the link to its PDF, nothing wider than the screen", async ({ page }) => {
    await page.goto(`/archive?account=${ACCOUNTS.dnbSavings}`);

    await account(page, "DNB sparekonto").getByRole("link", { name: "Kontoauszug 01.01.2025–31.12.2025" }).click();

    await expect(page.locator(".filed-under")).toHaveText("Abgelegt unter: DNB · DNB sparekonto");
    await expect(page.getByRole("link", { name: "PDF öffnen" })).toBeVisible();
    // Phones' browsers show no PDF within a page: only the link.
    await expect(page.locator("iframe.pdf")).toBeHidden();
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(page.viewportSize()!.width);
  });
});
