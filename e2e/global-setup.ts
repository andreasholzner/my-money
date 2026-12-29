// Starts the server on a fresh ledger, fills it, starts it again, and logs in as the owner
// does the first time: password, then the second factor's setup.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fill } from "./ledger";
import { startNorgesBank } from "./norges-bank";
import { startYahooFinance } from "./yahoo-finance";
import {
  BASE_URL,
  DATA_DIR_FILE,
  PASSWORD,
  PID_FILE,
  PORT,
  REPO,
  RUN_DIR,
  STATE_FILE,
} from "./server";
import { totp } from "./totp";

export default async function globalSetup() {
  fs.rmSync(RUN_DIR, { recursive: true, force: true });
  fs.mkdirSync(RUN_DIR, { recursive: true });
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "my-money-e2e-"));
  fs.writeFileSync(DATA_DIR_FILE, dataDir);
  // Started once to make the ledger, filled, and started again: starting
  // brings what the app derives in step with the history filled in, as
  // each change does (ADR-0010).
  const norgesBank = await startNorgesBank();
  const yahooFinance = await startYahooFinance();
  await stop(start(dataDir, norgesBank, yahooFinance));
  fill(path.join(dataDir, "ledger.db"));
  fs.writeFileSync(PID_FILE, String(start(dataDir, norgesBank, yahooFinance)));
  await serverAnswers();

  const session = await logIn();
  fs.writeFileSync(
    STATE_FILE,
    JSON.stringify({
      cookies: [
        {
          name: "my_money_session",
          value: session,
          domain: "localhost",
          path: "/",
          expires: -1,
          httpOnly: true,
          secure: true,
          sameSite: "Lax",
        },
      ],
      origins: [],
    }),
  );
}

// Starts the server on the ledger in `dataDir`, asking `norgesBank` for
// exchange rates and `yahooFinance` for prices, and gives its process id.
function start(dataDir: string, norgesBank: string, yahooFinance: string): number {
  const server = spawn(path.join(REPO, "target/debug/my-money"), [], {
    env: {
      ...process.env,
      MY_MONEY_DATA_DIR: dataDir,
      MY_MONEY_BIND_ADDR: `127.0.0.1:${PORT}`,
      MY_MONEY_PASSWORD: PASSWORD,
      MY_MONEY_SPA_DIR: path.join(REPO, "target/dx/my-money-ui/release/web/public"),
      // Never the real GitHub: nothing listens on the discard port, so the
      // deployed version compares as unknown and adds no line (US-78).
      MY_MONEY_GITHUB_API: "http://127.0.0.1:9",
      // Never the real Norges Bank either, but one answering as it does.
      MY_MONEY_NORGES_BANK_API: norgesBank,
      // Nor the real Yahoo Finance (US-59).
      MY_MONEY_YAHOO_FINANCE_API: yahooFinance,
    },
    stdio: ["ignore", "inherit", "inherit"],
    detached: true,
  });
  server.unref();
  return server.pid!;
}

// Stops the server `pid` once it answers, and waits until it is gone.
async function stop(pid: number) {
  await serverAnswers();
  process.kill(pid, "SIGTERM");
  for (let i = 0; i < 100; i++) {
    try {
      process.kill(pid, 0);
      await new Promise((resolve) => setTimeout(resolve, 100));
    } catch {
      return;
    }
  }
  throw new Error("the server did not stop");
}

async function serverAnswers() {
  for (let i = 0; i < 100; i++) {
    try {
      await fetch(`${BASE_URL}/login`);
      return;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  throw new Error("the server did not start");
}

async function logIn(): Promise<string> {
  const form = (fields: Record<string, string>) => ({
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams(fields).toString(),
    redirect: "manual" as const,
  });
  const login = await fetch(`${BASE_URL}/login`, form({ password: PASSWORD }));
  const session = /my_money_session=([^;]+)/.exec(login.headers.get("set-cookie") ?? "")?.[1];
  if (!session) throw new Error(`no session: ${login.status}`);
  const cookie = { cookie: `my_money_session=${session}` };
  const setup = await (await fetch(`${BASE_URL}/second-factor`, { headers: cookie })).text();
  const secret = /<code id="secret">([^<]+)<\/code>/.exec(setup)?.[1];
  if (!secret) throw new Error(`no secret on ${setup}`);
  const confirmed = await fetch(`${BASE_URL}/second-factor`, {
    ...form({ code: totp(secret) }),
    headers: { ...form({}).headers, ...cookie },
  });
  if (confirmed.status !== 200) throw new Error(`setup failed: ${confirmed.status}`);
  return session;
}
