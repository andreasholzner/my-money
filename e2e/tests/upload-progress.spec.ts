// US-17: an upload shows at once that it is under way, and what it showed
// before is gone as soon as new files are being chosen, which on the phone
// may take a while before the files are handed over.
import path from "node:path";
import { expect, test } from "@playwright/test";
import { REPO } from "../server";

const sample = (name: string) => path.join(REPO, "testdata", "statements", `${name}.pdf`);

test("choosing new files clears the last results, and the upload shows its progress", async ({ page }) => {
  await page.goto("/upload");
  const choose = page.getByLabel("PDFs oder Zips auswählen");
  await choose.setInputFiles([sample("dkb-old")]);
  const lines = page.locator(".upload-lines li");
  await expect(lines).toHaveCount(1);

  // The server's answer held back, as on a slow connection.
  let release!: () => void;
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route("**/api/statements", async (route) => {
    await held;
    await route.continue();
  });

  const chooser = page.waitForEvent("filechooser");
  await choose.click();
  await expect(lines).toHaveCount(0);
  await (await chooser).setFiles([sample("dkb-new"), sample("dnb-first")]);

  const status = page.getByRole("status");
  await expect(status).toBeVisible();
  await expect(status).toContainText("2 Dateien");
  await expect(page.getByRole("progressbar")).toBeVisible();
  await expect(choose).toBeDisabled();

  release();
  await expect(lines).toHaveCount(2);
  await expect(status).toHaveCount(0);
  await expect(choose).toBeEnabled();
});
