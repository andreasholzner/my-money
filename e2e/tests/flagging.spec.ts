// US-34: a statement failing a check is imported anyway and flagged, with
// the difference and the likely reason. The current account's March
// statement, uploaded here after January's, does not continue it (no
// statement for February) and does not add up (its first card payment read
// a cent off). Changes the server's state: runs after everything else.
import fs from "node:fs";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";
import { REPO } from "../server";

/** The DNB current account's sample with each `[from, to]` put in its text,
 * as the Rust tests change it: the PDF keeps its text uncompressed. */
function changed(changes: [string, string][]): Buffer {
  const bytes = fs.readFileSync(path.join(REPO, "testdata", "statements", "dnb-current.pdf"));
  for (const [from, to] of changes) {
    const at = bytes.indexOf(from, 0, "latin1");
    if (at < 0 || from.length !== to.length) throw new Error(`cannot change ${from}`);
    bytes.write(to, at, "latin1");
  }
  return bytes;
}

const march = changed([
  ["Ny saldo per 31.01.2025", "Ny saldo per 31.03.2025"],
  ["Saldo forrige utskrift 31.12.2024", "Saldo forrige utskrift 28.02.2025"],
  ["NOK 33.952,25", "NOK 77.165,41"],
  ["NOK 12.345,67", "NOK 55.558,83"],
  ["43,00", "43,01"],
]);

/** The flagged March statement's page in the archive, opened from the list. */
async function openMarch(page: Page) {
  await page.goto("/flagged");
  await page.locator(".flagged li").getByRole("link", { name: /01\.03\.2025–31\.03\.2025/ }).click();
  await expect(page.locator("h1")).toHaveText("Kontoauszug 01.03.2025–31.03.2025");
}

test.describe.configure({ mode: "serial" });

test("a statement failing its checks is imported, and the things to do lead to it flagged with why", async ({ page }) => {
  await page.goto("/upload");
  await page
    .getByLabel("PDFs oder Zips auswählen")
    .setInputFiles([{ name: "mars.pdf", mimeType: "application/pdf", buffer: march }]);
  await expect(page.locator(".upload-lines li")).toHaveText([
    "mars.pdfAbgelegt: DNB · DNB brukskonto · 01.03.2025–31.03.2025 · 18 Buchungen importiert",
  ]);

  await page.goto("/");
  await page.getByRole("button", { name: "Zu erledigen" }).click();
  await page.locator("#things-to-do").getByRole("link", { name: "1 Kontoauszug markiert" }).click();

  await expect(page).toHaveURL(/\/flagged$/);
  await expect(page.locator("h1")).toHaveText("Markierte Kontoauszüge");
  const flagged = page.locator(".flagged li");
  await expect(flagged).toHaveCount(1);
  await expect(flagged.getByRole("link").first()).toHaveText("DNB · DNB brukskonto · 01.03.2025–31.03.2025");
  await expect(flagged.locator(".does-not-add-up")).toContainText("wahrscheinlich eine Buchung nicht gelesen");
  await expect(flagged.locator(".does-not-continue .likely")).toHaveText(
    "Kontoauszug fehlt: 01.02.2025–28.02.2025",
  );
});

test("on the statement's page a failed continuity check is accepted with a reason, and taken back", async ({ page }) => {
  await openMarch(page);
  // Not adding up cannot be accepted.
  await expect(page.locator(".does-not-add-up .cannot-accept")).toBeVisible();
  await expect(page.locator(".does-not-add-up form")).toHaveCount(0);

  const continuity = page.locator(".does-not-continue");
  await continuity.getByLabel("Grund").fill("DNB hat für Februar keinen Kontoauszug ausgestellt");
  await continuity.getByRole("button", { name: "Akzeptieren" }).click();

  const accepted = page.locator(".flag.accepted");
  await expect(accepted.locator(".accepted-reason")).toHaveText(
    "Akzeptiert: DNB hat für Februar keinen Kontoauszug ausgestellt",
  );
  await expect(page.locator(".does-not-continue")).toHaveCount(0);

  await accepted.getByRole("button", { name: "Zurücknehmen" }).click();
  await expect(page.locator(".does-not-continue").getByLabel("Grund")).toBeVisible();
});

test("the account's page shows the flagged statement, and marks its transactions as possibly changing", async ({ page }) => {
  await page.goto(`/accounts/${ACCOUNTS.dnbCurrent}`);

  const flagged = page.locator(".account-flagged");
  await expect(flagged.locator("h2")).toHaveText("Markierte Kontoauszüge");
  await expect(flagged.locator("li").getByRole("link").first()).toHaveText("01.03.2025–31.03.2025");
  await expect(flagged.locator(".does-not-add-up")).toBeVisible();

  const changing = page.locator(".transactions .row", { has: page.locator(".line .possibly-changing") });
  await expect(changing.first()).toBeVisible();
  await changing.first().locator(".line").click();
  await expect(changing.first().locator("dd.possibly-changing")).toContainText("kann sich ändern, wenn er erneut gelesen wird");
});
