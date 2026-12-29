// US-60: a price entered by hand on a security's page, changed and
// removed. On the sold Altfonds, which has no other price, so that the
// other tests' figures stay as they are.
import { expect, test } from "@playwright/test";

test("a price is entered by hand on a security's page, changed and removed", async ({ page }) => {
  await page.goto("/securities");
  await page.getByRole("button", { name: "Verkaufte Wertpapiere zeigen" }).click();
  await page.getByRole("link", { name: "Altfonds" }).click();

  await expect(page.locator("h1")).toHaveText("Altfonds");
  await expect(page.locator(".security-price")).toHaveText("kein Kurs");
  await page.getByLabel("Tag").fill("2023-06-30");
  await page.getByLabel("Kurs in EUR").fill("12,5");
  await page.getByRole("button", { name: "Eintragen" }).click();

  const rows = page.locator("table.entered-prices tbody tr");
  await expect(rows.locator("td:not(.buttons)")).toHaveText(["30.06.2023", "12,50 EUR", "zählt"]);
  await expect(page.locator(".security-price")).toHaveText(
    "12,50 EUR 30.06.2023, von Hand eingegeben",
  );

  await rows.getByRole("button", { name: "Ändern" }).click();
  await expect(page.getByLabel("Tag")).toHaveValue("2023-06-30");
  await page.getByLabel("Kurs in EUR").fill("13,25");
  await page.getByRole("button", { name: "Eintragen" }).click();
  await expect(rows.locator("td:not(.buttons)")).toHaveText(["30.06.2023", "13,25 EUR", "zählt"]);

  await page.getByLabel("Tag").fill("2023-07-31");
  await page.getByLabel("Kurs in EUR").fill("abc");
  await page.getByRole("button", { name: "Eintragen" }).click();
  await expect(page.getByRole("alert")).toHaveText("Kein gültiger Kurs.");

  // Changed to another day, it is there only.
  await rows.getByRole("button", { name: "Ändern" }).click();
  await page.getByLabel("Tag").fill("2023-07-31");
  await page.getByRole("button", { name: "Eintragen" }).click();
  await expect(rows.locator("td:not(.buttons)")).toHaveText(["31.07.2023", "13,25 EUR", "zählt"]);

  await rows.getByRole("button", { name: "Entfernen" }).click();
  await expect(rows).toHaveCount(0);
  await expect(page.locator(".security-price")).toHaveText("kein Kurs");
});
