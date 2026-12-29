// Yahoo Finance for the server under test (US-59): its search finds the
// fixture's funds by their ISINs, and its chart has no prices of them,
// answered as Yahoo Finance answers a period it has none in, so the held
// fund's value comes from the history's price and nothing is listed among
// the things to do.
import http from "node:http";
import type { AddressInfo } from "node:net";

export const FUND_ISIN = "XX0000000001";
// The fund sold, whose prices the graph of the securities asks for (US-62).
export const SOLD_FUND_ISIN = "XX0000000002";

const SYMBOLS: Record<string, string> = {
  [FUND_ISIN]: "0P0000WELT.F",
  [SOLD_FUND_ISIN]: "0P0000ALT.F",
};

// The answer to `url`, as Yahoo Finance's API gives it.
function answer(url: URL): [number, unknown] {
  if (url.pathname === "/v1/finance/search") {
    const symbol = SYMBOLS[url.searchParams.get("q") ?? ""];
    const quotes = symbol ? [{ quoteType: "MUTUALFUND", symbol }] : [];
    return [200, { quotes }];
  }
  if (url.pathname.startsWith("/v8/finance/chart/")) {
    return [
      400,
      {
        chart: {
          result: null,
          error: { code: "Bad Request", description: "Data doesn't exist for startDate" },
        },
      },
    ];
  }
  return [404, { error: "not found" }];
}

// Starts it on a free port, never keeping the test run from ending; gives
// the API's address, for `MY_MONEY_YAHOO_FINANCE_API`.
export async function startYahooFinance(): Promise<string> {
  const server = http.createServer((request, response) => {
    const [status, body] = answer(new URL(request.url ?? "/", "http://localhost"));
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  server.unref();
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
}
