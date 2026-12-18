// Stops the server and removes its ledger.
import fs from "node:fs";
import { DATA_DIR_FILE, PID_FILE } from "./server";

export default async function globalTeardown() {
  const pid = Number(fs.readFileSync(PID_FILE, "utf8"));
  try {
    process.kill(pid, "SIGTERM");
  } catch {
    // Gone already.
  }
  // Once it has closed the ledger.
  for (let i = 0; i < 50; i++) {
    try {
      process.kill(pid, 0);
      await new Promise((resolve) => setTimeout(resolve, 100));
    } catch {
      break;
    }
  }
  fs.rmSync(fs.readFileSync(DATA_DIR_FILE, "utf8"), { recursive: true, force: true });
}
