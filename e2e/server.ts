// Where the server under test runs, and what the setup leaves for the tests.
import path from "node:path";

export const PORT = 3917;
// `localhost` rather than 127.0.0.1: the browser keeps the `Secure` session
// cookie only from a secure origin, which localhost counts as.
export const BASE_URL = `http://localhost:${PORT}`;
export const PASSWORD = "e2e password";
export const REPO = path.resolve(__dirname, "..");
export const RUN_DIR = path.join(__dirname, ".run");
export const STATE_FILE = path.join(RUN_DIR, "state.json");
export const PID_FILE = path.join(RUN_DIR, "server.pid");
export const DATA_DIR_FILE = path.join(RUN_DIR, "data-dir");
