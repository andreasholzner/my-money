// The single-page app driven in a headless browser against the real server
// (US-70, US-16): the ledger is real, filled before the run, and the login
// goes through the real login screen. Run by `scripts/e2e.sh`, which builds
// the app and the server first.
import { defineConfig, devices } from "@playwright/test";
import { BASE_URL, STATE_FILE } from "./server";

export default defineConfig({
  testDir: "./tests",
  globalSetup: "./global-setup.ts",
  globalTeardown: "./global-teardown.ts",
  // One server, one ledger, read only by the tests: they may run side by
  // side. Those that change the server's state the others see run after
  // them, one project after the other: the uploads, which leave documents to
  // file (US-19) among the things to do; the filing, which files or deletes
  // all of them, making and numbering accounts; and the "dismissing" (the
  // things to do, the API key). The archive (US-20) is looked at once the
  // filing is done; the refiling (US-22) changes it; the flagging (US-34)
  // uploads a statement failing its checks; the payees (US-36, US-37, US-83)
  // change them; the review (US-40) changes payees and categories;
  // setting categories (US-41) changes categories; splitting (US-42)
  // changes them too; the category tree (US-43) changes categories; and
  // the transfers (US-47); and setting categories from a report (US-51)
  // runs last.
  fullyParallel: true,
  forbidOnly: true,
  reporter: "list",
  use: {
    baseURL: BASE_URL,
    storageState: STATE_FILE,
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "desktop",
      use: { ...devices["Desktop Chrome"] },
      testIgnore: /phone|upload|to-file|dismissing|archive|refile|flagging|payee|review|categor|split|transfers|drill/,
    },
    { name: "phone", use: { ...devices["Pixel 7"] }, testMatch: /phone/ },
    {
      name: "uploading",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /upload/,
      dependencies: ["desktop", "phone"],
    },
    {
      name: "filing",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /to-file/,
      dependencies: ["uploading"],
    },
    {
      name: "archive",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /archive/,
      dependencies: ["filing"],
    },
    {
      name: "dismissing",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /dismissing/,
      dependencies: ["filing"],
    },
    {
      name: "refiling",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /refile/,
      dependencies: ["archive", "dismissing"],
    },
    {
      name: "flagging",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /flagging/,
      dependencies: ["refiling"],
    },
    {
      name: "payees",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /payee/,
      dependencies: ["flagging"],
    },
    {
      name: "review",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /review/,
      dependencies: ["payees"],
    },
    {
      name: "categories",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /category/,
      dependencies: ["review"],
    },
    {
      name: "splitting",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /split/,
      dependencies: ["categories"],
    },
    {
      name: "category tree",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /categories/,
      dependencies: ["splitting"],
    },
    {
      name: "transfers",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /transfers/,
      dependencies: ["category tree"],
    },
    {
      name: "drill-down",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /drill/,
      dependencies: ["transfers"],
    },
  ],
});
