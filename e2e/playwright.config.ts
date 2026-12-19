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
  // side. The upload fills the statement archive, which no other test looks
  // at. Only the "dismissing" project changes the server's state the others
  // see (the things to do, the API key), so it runs after all the others.
  fullyParallel: true,
  forbidOnly: true,
  reporter: "list",
  use: {
    baseURL: BASE_URL,
    storageState: STATE_FILE,
    trace: "retain-on-failure",
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"] }, testIgnore: /phone|dismissing/ },
    { name: "phone", use: { ...devices["Pixel 7"] }, testMatch: /phone/ },
    {
      name: "dismissing",
      use: { ...devices["Desktop Chrome"] },
      testMatch: /dismissing/,
      dependencies: ["desktop", "phone"],
    },
  ],
});
