// Norges Bank for the server under test (US-45): its daily exchange rates
// as the real one answers them, in CSV, without the network. A euro is
// 11.75 kroner on every weekday; there is no rate of any other currency,
// answered as Norges Bank answers a period it has none in.
import http from "node:http";
import type { AddressInfo } from "node:net";

export const NOK_PER_EURO = "11.75";

const HEADER =
  "FREQ;Frequency;BASE_CUR;Base Currency;QUOTE_CUR;Quote Currency;TENOR;Tenor;DECIMALS;" +
  "CALCULATED;UNIT_MULT;Unit Multiplier;COLLECTION;Collection Indicator;TIME_PERIOD;OBS_VALUE";

// The answer to `url`, as Norges Bank's API gives it.
function answer(url: URL): [number, string] {
  const asked = /^\/api\/data\/EXR\/B\.([A-Z]+)\.NOK\.SP$/.exec(url.pathname);
  const from = url.searchParams.get("startPeriod");
  const through = url.searchParams.get("endPeriod");
  if (!asked || !from || !through) return [400, "bad request"];
  if (asked[1] !== "EUR") return [404, "No data"];
  const rows = [HEADER];
  for (let day = new Date(`${from}T00:00:00Z`); day <= new Date(`${through}T00:00:00Z`); ) {
    if (day.getUTCDay() !== 0 && day.getUTCDay() !== 6) {
      rows.push(
        "B;Business;EUR;Euro;NOK;Norwegian krone;SP;Spot;4;false;0;Units;C;" +
          `ECB concertation time 14:15 CET;${day.toISOString().slice(0, 10)};${NOK_PER_EURO}`,
      );
    }
    day = new Date(day.getTime() + 24 * 60 * 60 * 1000);
  }
  return rows.length > 1 ? [200, rows.join("\n") + "\n"] : [404, "No data"];
}

// Starts it on a free port, never keeping the test run from ending; gives
// the API's address, for `MY_MONEY_NORGES_BANK_API`.
export async function startNorgesBank(): Promise<string> {
  const server = http.createServer((request, response) => {
    const [status, body] = answer(new URL(request.url ?? "/", "http://localhost"));
    response.writeHead(status, { "content-type": "text/csv" });
    response.end(body);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  server.unref();
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/api`;
}
