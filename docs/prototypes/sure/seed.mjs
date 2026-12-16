// PROTOTYPE, wipe me. Seeds a fresh Sure with DUMMY data shaped like the real
// history (never real data): the same data as the Wealthfolio prototype (same
// generator and random seed). Also answers checklist item 5: everything below
// goes in through Sure's public REST API (/api/v1, X-Api-Key). setup.rb has
// already created what the API cannot: the user, the API key and the accounts.
//
//   node seed.mjs < setup-output.json      (reset.sh does this)

import { readFileSync } from "node:fs";

const BASE = process.env.SURE_URL ?? "http://localhost:3000";
const setup = JSON.parse(readFileSync(0, "utf8").trim().split("\n").pop());
const KEY = setup.api_key;
const A = setup.accounts;

async function api(method, path, body) {
  for (let attempt = 0; ; attempt++) {
    const res = await fetch(`${BASE}/api/v1${path}`, {
      method,
      headers: { "content-type": "application/json", "X-Api-Key": KEY },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await res.text();
    if (res.ok) return text ? JSON.parse(text) : undefined;
    if (res.status >= 500 && attempt < 3) { await new Promise((r) => setTimeout(r, 500)); continue; }
    throw new Error(`${method} ${path} -> ${res.status}: ${text.slice(0, 500)}`);
  }
}

// Runs fn over items with a few requests in flight at once.
async function pool(items, n, fn) {
  const out = new Array(items.length);
  let next = 0;
  await Promise.all(Array.from({ length: n }, async () => {
    while (next < items.length) { const i = next++; out[i] = await fn(items[i], i); }
  }));
  return out;
}

// Same deterministic generator as the Wealthfolio prototype.
let seed = 42;
const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31);
const between = (lo, hi) => Math.round((lo + rnd() * (hi - lo)) * 100) / 100;
const pick = (xs) => xs[Math.floor(rnd() * xs.length)];
const day = (y, m, d) => `${y}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}`;

const EURNOK = { 2022: 10.1, 2023: 11.4, 2024: 11.6, 2025: 11.7, 2026: 11.6 };
const START = 2022, END_Y = 2026, END_M = 11;
const CATEGORIZE_UNTIL = "2026-10-31";
const months = [];
for (let y = START; y <= END_Y; y++) for (let m = 1; m <= 12; m++) if (y < END_Y || m <= END_M) months.push([y, m]);

async function main() {
  // ---- categories: Sure's defaults plus a few subcategories -----------------
  const cats = { ...setup.categories };
  const sub = async (name, parent) => {
    const r = await api("POST", "/categories", { category: { name, parent_id: cats[parent] } });
    cats[name] = r.id;
  };
  for (const [name, parent] of [
    ["Salary", "Income"], ["Tax refund", "Income"], ["Refunds", "Income"],
    ["Electricity", "Utilities"], ["Phone", "Utilities"], ["Internet", "Utilities"],
    ["Public transit", "Transportation"], ["Streaming", "Subscriptions"],
    ["Restaurants", "Food & Drink"], ["Bars & Alcohol", "Food & Drink"], ["Pharmacy", "Healthcare"],
    ["Electronics", "Shopping"], ["Online shopping", "Shopping"], ["Home goods", "Shopping"],
  ]) await sub(name, parent);
  cats.Education = (await api("POST", "/categories", { category: { name: "Education" } })).id;

  // ---- cash transactions -------------------------------------------------
  const rows = [];
  const tx = (account, nature, date, amount, payee, category, splits) =>
    rows.push({ account, currency: account === A.n26 ? "EUR" : "NOK", nature, date, amount, payee, category, splits });
  const dnb = A.dnb, n26 = A.n26;

  for (const [y, m] of months) {
    tx(dnb, "income", day(y, m, 20), 52000 + (y - START) * 1500, "Arbeidsgiver AS", "Salary");
    tx(dnb, "expense", day(y, m, 1), 14500 + (y - START) * 400, "Utleier Hansen", "Mortgage / Rent");
    tx(dnb, "expense", day(y, m, 15), between(m <= 3 || m >= 11 ? 1400 : 500, m <= 3 || m >= 11 ? 2600 : 900), "Tibber Norge AS", "Electricity");
    tx(dnb, "expense", day(y, m, 10), 449, "Telenor Norge AS", "Phone");
    tx(dnb, "expense", day(y, m, 10), 699, "Altibox AS", "Internet");
    tx(dnb, "expense", day(y, m, 2), 899, "Ruter AS", "Public transit");
    tx(dnb, "expense", day(y, m, 5), 599, "SATS Norge", "Sports & Fitness");
    tx(dnb, "expense", day(y, m, 7), 179, "Netflix", "Streaming");
    for (let i = 0; i < 8; i++) {
      const payee = pick(["REMA 1000", "KIWI", "Coop Extra", "Meny"]);
      const amount = between(120, 1300);
      const d = 1 + Math.floor(rnd() * 28);
      if (payee === "Coop Extra" && amount > 700) {
        const home = Math.round(amount * 0.3 * 100) / 100;
        tx(dnb, "expense", day(y, m, d), amount, payee, null, [["Groceries", amount - home], ["Home goods", home]]);
      } else tx(dnb, "expense", day(y, m, d), amount, payee, "Groceries");
    }
    for (let i = 0; i < 2; i++)
      tx(dnb, "expense", day(y, m, 1 + Math.floor(rnd() * 28)), between(350, 1400), pick(["Peppes Pizza", "Egon", "Lille Saigon"]), "Restaurants");
    if (rnd() < 0.5) tx(dnb, "expense", day(y, m, 12), between(200, 700), "Vinmonopolet", "Bars & Alcohol");
    if (rnd() < 0.4) tx(dnb, "expense", day(y, m, 18), between(90, 450), "Apotek 1", "Pharmacy");
    if (rnd() < 0.25) {
      const amount = between(600, 2400);
      tx(dnb, "expense", day(y, m, 22), amount, "Clas Ohlson", null, [["Electronics", amount - 199], ["Home Improvement", 199]]);
    }
    if (m % 3 === 0) tx(dnb, "expense", day(y, m, 28), 45, "DNB gebyr", "Fees");
    if (m === 6) tx(dnb, "income", day(y, m, 24), between(2000, 9000), "Skatteetaten", "Tax refund");
    if (m === 12) tx(dnb, "expense", day(y, m, 15), between(1500, 4000), "Vipps: julegaver", "Gifts & Donations");

    tx(n26, "expense", day(y, m, 3), 10.99, "Spotify AB", "Streaming");
    const inGermany = m === 7 || m === 8 || m === 12;
    for (let i = 0; i < (inGermany ? 6 : 1); i++)
      tx(n26, "expense", day(y, m, 1 + Math.floor(rnd() * 27)), between(15, 120), pick(["LIDL", "EDEKA", "REWE"]), "Groceries");
    if (inGermany) {
      tx(n26, "expense", day(y, m, 2), between(60, 180), "Deutsche Bahn", "Travel");
      tx(n26, "expense", day(y, m, 9), between(40, 110), pick(["Gasthaus Krone", "Pizzeria Roma"]), "Restaurants");
    }
    if (rnd() < 0.3) {
      const amount = between(40, 250);
      tx(n26, "expense", day(y, m, 14), amount, "Amazon EU", null, [["Online shopping", amount - 24.9], ["Education", 24.9]]);
    }
    if (m === 4) tx(n26, "income", day(y, m, 11), between(30, 150), "Techniker Krankenkasse", "Refunds");
  }

  // Payees become merchants.
  // Payees become merchants; the API creates merchants only from an uploaded CSV.
  const form = new FormData();
  const csv = "name\n" + [...new Set(rows.map((r) => r.payee))].map((n) => `"${n}"`).join("\n");
  form.append("file", new Blob([csv], { type: "text/csv" }), "merchants.csv");
  const up = await fetch(`${BASE}/api/v1/merchants`, { method: "POST", headers: { "X-Api-Key": KEY }, body: form });
  if (!up.ok) throw new Error(`merchant CSV -> ${up.status}: ${await up.text()}`);
  const merchants = {};
  for (let page = 1; ; page++) {
    const r = await api("GET", `/merchants?per_page=100&page=${page}`);
    const list = r.merchants ?? r.data ?? r;
    for (const m of list) merchants[m.name] = m.id;
    if (list.length < 100) break;
  }

  // The same running number for the same row on every run makes re-imports idempotent.
  let t0 = Date.now();
  const created = await pool(rows, 8, (r, i) => {
    const categorize = r.date <= CATEGORIZE_UNTIL;
    return api("POST", "/transactions", {
      transaction: {
        account_id: r.account, date: r.date, amount: r.amount.toFixed(2), currency: r.currency,
        name: r.payee, nature: r.nature, merchant_id: merchants[r.payee],
        category_id: categorize && r.category ? cats[r.category] : undefined,
        source: "prototype-seed", external_id: `row-${i}`,
      },
    });
  });
  console.log(`cash transactions: ${created.length} in ${((Date.now() - t0) / 1000).toFixed(1)} s`);

  const toSplit = rows.map((r, i) => [r, created[i]]).filter(([r]) => r.splits && r.date <= CATEGORIZE_UNTIL);
  await pool(toSplit, 4, ([r, c]) => api("POST", `/transactions/${c.id}/split`, {
    split: { splits: r.splits.map(([cat, amount]) => ({ name: `${r.payee}: ${cat}`, amount: amount.toFixed(2), category_id: cats[cat] })) },
  }));
  console.log(`split: ${toSplit.length}, left uncategorized: ${rows.filter((r) => r.date > CATEGORIZE_UNTIL).length}`);

  // ---- NOK <-> EUR transfers ------------------------------------------------
  // The API cannot create a transfer between two cash accounts, so both legs go in
  // as plain transactions. Linking them is checked separately (see FINDINGS.md).
  const legs = [];
  for (const [y, m] of months) if (m % 3 === 1) legs.push([dnb, n26, day(y, m, 21), 10000, 10000 / EURNOK[y], "Overføring til N26"]);
  legs.push([n26, dnb, day(2024, 9, 5), 1500, 1500 * EURNOK[2024], "Rücküberweisung"]);
  const transferLegs = [];
  // Without an explicit currency the API books the amount in the family's currency
  // (NOK), even on the EUR account, so every leg names its currency.
  const cur = (acct) => (acct === n26 ? "EUR" : "NOK");
  for (const [from, to, date, out, inn, name] of legs) {
    const o = await api("POST", "/transactions", { transaction: { account_id: from, date, amount: out.toFixed(2), currency: cur(from), name, nature: "expense", source: "prototype-seed", external_id: `tr-out-${date}-${from}` } });
    const n = await api("POST", "/transactions", { transaction: { account_id: to, date, amount: inn.toFixed(2), currency: cur(to), name, nature: "income", source: "prototype-seed", external_id: `tr-in-${date}-${to}` } });
    transferLegs.push([o.id, n.id]);
  }
  console.log(`cross-currency transfers (two plain legs each): ${legs.length}`);
  console.log(JSON.stringify({ transferLegs }));

  // ---- securities -------------------------------------------------------------
  // Funding the securities accounts: a "deposit" trade with transfer_account_id is a real transfer.
  const fund = (to, from, date, amount) => api("POST", "/trades", { trade: { account_id: to, type: "deposit", date, amount, transfer_account_id: from } });
  await fund(A.ask, dnb, day(2022, 3, 1), 60000);
  await fund(A.ask, dnb, day(2022, 6, 1), 20000);
  await fund(A.ask, dnb, day(2023, 6, 1), 15000);
  await fund(A.depot, n26, day(2022, 9, 1), 2000);

  // Tickers are Sure's own security ids (ticker|exchange|provider) as its search
  // returns them. "EQNR|XOSL" resolved silently to the NYSE listing in USD.
  const trade = (account, type, date, sec, qty, price, fee = 0, currency) =>
    api("POST", "/trades", { trade: { account_id: account, type, date, qty, price, fee, currency, ...sec } });
  const eq = await trade(A.ask, "buy", day(2022, 3, 10), { ticker: "EQNR.OL|OSL|yahoo_finance" }, 150, 330, 29, "NOK");
  await api("POST", "/trades", { trade: { account_id: A.ask, type: "dividend", date: day(2023, 5, 25), amount: 1110, currency: "NOK", ticker: "EQNR.OL|OSL|yahoo_finance" } });
  await trade(A.ask, "sell", day(2024, 5, 15), { ticker: "EQNR.OL|OSL|yahoo_finance" }, 150, 305, 29, "NOK");
  const fb = await trade(A.ask, "buy", day(2022, 6, 15), { manual_ticker: "DUMMYGLOBAL" }, 50, 350, 0, "NOK");
  await trade(A.ask, "buy", day(2023, 6, 15), { manual_ticker: "DUMMYGLOBAL" }, 35, 410, 0, "NOK");
  await trade(A.ask, "sell", day(2025, 2, 20), { manual_ticker: "DUMMYGLOBAL" }, 85, 475, 0, "NOK");
  await trade(A.depot, "buy", day(2022, 9, 12), { ticker: "SAP.DE|XETR|yahoo_finance" }, 20, 88, 4.9, "EUR");
  await trade(A.depot, "sell", day(2025, 6, 10), { ticker: "SAP.DE|XETR|yahoo_finance" }, 20, 255, 4.9, "EUR");

  // Monthly manual prices for the fund (same series as the Wealthfolio prototype).
  const fundSecurityId = fb.security?.id ?? fb.trade?.security?.id ?? fb.security_id;
  let price = 340;
  const prices = [];
  for (const [y, m] of months) {
    if (y < 2022 || (y === 2022 && m < 6) || y > 2025 || (y === 2025 && m > 3)) continue;
    price = Math.round(price * (1 + (rnd() - 0.42) * 0.06) * 100) / 100;
    prices.push({ date: day(y, m, 15), price, currency: "NOK" });
  }
  await api("POST", "/security_prices", { security_id: fundSecurityId, prices });
  console.log(`securities: EQNR (NOK), DUMMYGLOBAL (NOK, ${prices.length} manual prices), SAP (EUR)`);
  console.log("done");
}

main().catch((e) => { console.error(e); process.exit(1); });
