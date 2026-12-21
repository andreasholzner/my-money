// US-36: a payment through PayPal has the shop the statement text names
// behind it as payee, and one transaction's payee is set by hand in its
// details, to an existing payee or a new one. Runs once the statements are
// uploaded (upload.spec.ts), and last, as it changes a payee.
import { expect, test } from "@playwright/test";
import { ACCOUNTS } from "../fixture";

const rows = ".transactions li.row";

test("the shop behind PayPal is the payee, and a transaction's payee can be set by hand", async ({
  page,
}) => {
  await page.goto(`/accounts/${ACCOUNTS.n26}`);
  const paypal = page.locator(rows).filter({ hasText: "Ihr Einkauf bei" });
  await expect(paypal.locator(".line .payee")).toHaveText("Beispiel Laden");

  await paypal.locator(".line").click();
  await paypal.getByRole("button", { name: "Empfänger ändern" }).click();
  // An existing payee, whatever the case it is typed in.
  await paypal.getByLabel("Empfänger", { exact: true }).fill("rewe markt gmbh");
  await paypal.getByRole("button", { name: "Speichern" }).click();
  await expect(paypal.locator(".line .payee")).toHaveText("REWE Markt GmbH");

  // A new one; it stays.
  await paypal.getByRole("button", { name: "Empfänger ändern" }).click();
  await paypal.getByLabel("Empfänger", { exact: true }).fill("Beispiel Laden Online");
  await paypal.getByRole("button", { name: "Speichern" }).click();
  await expect(paypal.locator(".line .payee")).toHaveText("Beispiel Laden Online");
  await page.reload();
  await expect(page.locator(rows).filter({ hasText: "Ihr Einkauf bei" }).locator(".line .payee")).toHaveText(
    "Beispiel Laden Online",
  );
});
