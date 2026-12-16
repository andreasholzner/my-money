// PROTOTYPE, wipe me. Seeds a fresh Wealthfolio with DUMMY data shaped like the
// real history (never real data). Also answers checklist item 5: everything here,
// splits and payees included, goes in through Wealthfolio's own HTTP API.
//
//   node seed.mjs            (server from compose.yml on localhost:8088, password "prototype")

const BASE = process.env.WF_URL ?? "http://localhost:8088";
const ORIGIN = { origin: BASE };
let cookie = "";

async function api(method, path, body) {
  const res = await fetch(`${BASE}/api/v1${path}`, {
    method,
    headers: { "content-type": "application/json", cookie, ...ORIGIN },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${path} -> ${res.status}: ${text.slice(0, 500)}`);
  return text ? JSON.parse(text) : undefined;
}

async function login() {
  const res = await fetch(`${BASE}/api/v1/auth/login`, {
    method: "POST",
    headers: { "content-type": "application/json", ...ORIGIN },
    body: JSON.stringify({ password: process.env.WF_PASSWORD ?? "prototype" }),
  });
  if (!res.ok) throw new Error(`login ${res.status}`);
  cookie = res.headers.get("set-cookie").split(";")[0];
}

// Deterministic pseudo-random numbers so every run produces the same dummy data.
let seed = 42;
const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31);
const between = (lo, hi) => Math.round((lo + rnd() * (hi - lo)) * 100) / 100;
const pick = (xs) => xs[Math.floor(rnd() * xs.length)];
const iso = (y, m, d) => `${y}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}T12:00:00Z`;

// Rough NOK per EUR by year, only to make transfer amounts plausible.
const EURNOK = { 2022: 10.1, 2023: 11.4, 2024: 11.6, 2025: 11.7, 2026: 11.6 };
const START = 2022, END_Y = 2026, END_M = 11;
// Everything after this date stays uncategorized: the "to review" pile.
const CATEGORIZE_UNTIL = "2026-10-31";

const months = [];
for (let y = START; y <= END_Y; y++) for (let m = 1; m <= 12; m++) if (y < END_Y || m <= END_M) months.push([y, m]);

async function main() {
  await login();
  await api("PUT", "/settings", { baseCurrency: "NOK", onboardingCompleted: true, timezone: "Europe/Oslo" });

  const acct = async (name, accountType, currency) =>
    api("POST", "/accounts", {
      name, accountType, currency, group: null, isDefault: false, isActive: true, isArchived: false,
      trackingMode: "TRANSACTIONS",
    });
  const dnb = await acct("DNB Brukskonto", "CASH", "NOK");
  const n26 = await acct("N26 Girokonto", "CASH", "EUR");
  const ask = await acct("DNB Aksjesparekonto", "SECURITIES", "NOK");
  const depot = await acct("EUR Depot", "SECURITIES", "EUR");
  await api("PUT", "/spending/settings", { enabled: true, accountIds: [dnb.id, n26.id], excludedCategoryIds: [] });

  // ---- cash transactions -------------------------------------------------
  const rows = []; // {activity, category?, splits?}
  const tx = (account, type, date, amount, payee, category, splits) => {
    rows.push({
      activity: { accountId: account.id, activityType: type, activityDate: date, currency: account.currency,
        amount: amount.toFixed(2), notes: payee, needsReview: false },
      category, splits,
    });
  };
  const S = "spending_categories", I = "income_sources";

  for (const [y, m] of months) {
    // NOK current account
    tx(dnb, "DEPOSIT", iso(y, m, 20), 52000 + (y - START) * 1500, "Arbeidsgiver AS", [I, "cat_income_salary"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 1), 14500 + (y - START) * 400, "Utleier Hansen", [S, "cat_housing_rent"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 15), between(m <= 3 || m >= 11 ? 1400 : 500, m <= 3 || m >= 11 ? 2600 : 900), "Tibber Norge AS", [S, "cat_housing_utilities"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 10), 449, "Telenor Norge AS", [S, "cat_bills_phone"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 10), 699, "Altibox AS", [S, "cat_bills_internet"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 2), 899, "Ruter AS", [S, "cat_transport_public"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 5), 599, "SATS Norge", [S, "cat_health_fitness"]);
    tx(dnb, "WITHDRAWAL", iso(y, m, 7), 179, "Netflix", [S, "cat_entertainment_streaming"]);
    for (let i = 0; i < 8; i++) {
      const payee = pick(["REMA 1000", "KIWI", "Coop Extra", "Meny"]);
      const amount = between(120, 1300);
      const day = 1 + Math.floor(rnd() * 28);
      if (payee === "Coop Extra" && amount > 700) {
        // A big Coop trip that also bought household goods: a split transaction.
        const home = Math.round(amount * 0.3 * 100) / 100;
        tx(dnb, "WITHDRAWAL", iso(y, m, day), amount, payee, null, [
          { taxonomyId: S, categoryId: "cat_groceries", amount: (amount - home).toFixed(2) },
          { taxonomyId: S, categoryId: "cat_shopping_home", amount: home.toFixed(2), note: "Household" },
        ]);
      } else tx(dnb, "WITHDRAWAL", iso(y, m, day), amount, payee, [S, "cat_groceries"]);
    }
    for (let i = 0; i < 2; i++)
      tx(dnb, "WITHDRAWAL", iso(y, m, 1 + Math.floor(rnd() * 28)), between(350, 1400), pick(["Peppes Pizza", "Egon", "Lille Saigon"]), [S, "cat_food_restaurants"]);
    if (rnd() < 0.5) tx(dnb, "WITHDRAWAL", iso(y, m, 12), between(200, 700), "Vinmonopolet", [S, "cat_food_alcohol"]);
    if (rnd() < 0.4) tx(dnb, "WITHDRAWAL", iso(y, m, 18), between(90, 450), "Apotek 1", [S, "cat_health_pharmacy"]);
    if (rnd() < 0.25) {
      const amount = between(600, 2400);
      tx(dnb, "WITHDRAWAL", iso(y, m, 22), amount, "Clas Ohlson", null, [
        { taxonomyId: S, categoryId: "cat_shopping_electronics", amount: (amount - 199).toFixed(2) },
        { taxonomyId: S, categoryId: "cat_housing_maintenance", amount: "199.00", note: "Screws, tape" },
      ]);
    }
    if (m % 3 === 0) tx(dnb, "WITHDRAWAL", iso(y, m, 28), 45, "DNB gebyr", [S, "cat_fees_bank"]);
    if (m === 6) tx(dnb, "DEPOSIT", iso(y, m, 24), between(2000, 9000), "Skatteetaten", [I, "cat_income_tax_refund"]);
    if (m === 12) tx(dnb, "WITHDRAWAL", iso(y, m, 15), between(1500, 4000), "Vipps: julegaver", [S, "cat_gifts"]);

    // EUR current account
    tx(n26, "WITHDRAWAL", iso(y, m, 3), 10.99, "Spotify AB", [S, "cat_entertainment_streaming"]);
    const inGermany = m === 7 || m === 8 || m === 12;
    for (let i = 0; i < (inGermany ? 6 : 1); i++)
      tx(n26, "WITHDRAWAL", iso(y, m, 1 + Math.floor(rnd() * 27)), between(15, 120), pick(["LIDL", "EDEKA", "REWE"]), [S, "cat_groceries"]);
    if (inGermany) {
      tx(n26, "WITHDRAWAL", iso(y, m, 2), between(60, 180), "Deutsche Bahn", [S, "cat_travel"]);
      tx(n26, "WITHDRAWAL", iso(y, m, 9), between(40, 110), pick(["Gasthaus Krone", "Pizzeria Roma"]), [S, "cat_food_restaurants"]);
    }
    if (rnd() < 0.3) {
      const amount = between(40, 250);
      tx(n26, "WITHDRAWAL", iso(y, m, 14), amount, "Amazon EU", null, [
        { taxonomyId: S, categoryId: "cat_shopping_online", amount: (amount - 24.9).toFixed(2) },
        { taxonomyId: S, categoryId: "cat_education", amount: "24.90", note: "Book" },
      ]);
    }
    if (m === 4) tx(n26, "DEPOSIT", iso(y, m, 11), between(30, 150), "Techniker Krankenkasse", [I, "cat_income_refunds"]);
  }

  const created = [];
  for (let i = 0; i < rows.length; i += 400) {
    const chunk = rows.slice(i, i + 400);
    const res = await api("POST", "/activities/bulk", { creates: chunk.map((r) => r.activity) });
    if (res.errors?.length) throw new Error(JSON.stringify(res.errors.slice(0, 3)));
    created.push(...res.created);
  }
  // The server assigns its own ids; map them back by position (checked by payee and amount).
  rows.forEach((r, i) => {
    const c = created[i];
    if (c.notes !== r.activity.notes || Number(c.amount) !== Number(r.activity.amount)) throw new Error(`order mismatch at ${i}`);
    r.activity.id = c.id;
  });
  console.log(`cash activities: ${created.length}`);

  // ---- categories and splits ---------------------------------------------
  const toAssign = rows.filter((r) => r.category && r.activity.activityDate.slice(0, 10) <= CATEGORIZE_UNTIL);
  for (let i = 0; i < toAssign.length; i += 1000)
    await api("POST", "/spending/assignments/bulk", toAssign.slice(i, i + 1000).map((r) => ({
      activityId: r.activity.id, taxonomyId: r.category[0], categoryId: r.category[1],
    })));
  const toSplit = rows.filter((r) => r.splits && r.activity.activityDate.slice(0, 10) <= CATEGORIZE_UNTIL);
  for (const r of toSplit) await api("PUT", `/spending/activities/${r.activity.id}/splits`, r.splits);
  console.log(`categorized: ${toAssign.length}, split: ${toSplit.length}, left uncategorized: ${rows.length - toAssign.length - toSplit.length}`);

  // ---- transfers -----------------------------------------------------------
  const transfer = (from, to, date, sourceAmount, destinationAmount, notes) =>
    api("POST", "/activities/transfer-pair", {
      fromAccountId: from.id, toAccountId: to.id, activityDate: date,
      sourceAmount: sourceAmount.toFixed(2), destinationAmount: destinationAmount.toFixed(2),
      sourceCurrency: from.currency, destinationCurrency: to.currency, notes,
    });
  let transfers = 0;
  for (const [y, m] of months) if (m % 3 === 1) {
    await transfer(dnb, n26, iso(y, m, 21), 10000, 10000 / EURNOK[y], "Overføring til N26"); transfers++;
  }
  await transfer(n26, dnb, iso(2024, 9, 5), 1500, 1500 * EURNOK[2024], "Rücküberweisung"); transfers++;

  // ---- securities ------------------------------------------------------------
  await transfer(dnb, ask, iso(2022, 3, 1), 60000, 60000, "Til aksjesparekonto");
  await transfer(dnb, ask, iso(2022, 6, 1), 20000, 20000, "Til aksjesparekonto");
  await transfer(dnb, ask, iso(2023, 6, 1), 15000, 15000, "Til aksjesparekonto");
  await transfer(n26, depot, iso(2022, 9, 1), 2000, 2000, "Depot funding");
  transfers += 4;

  const trade = (account, type, date, asset, quantity, unitPrice, fee = 0) =>
    api("POST", "/activities", {
      accountId: account.id, activityType: type, activityDate: date, currency: account.currency,
      quantity: String(quantity), unitPrice: String(unitPrice), fee: String(fee), needsReview: false, asset,
    });
  const equinor = { symbol: "EQNR", exchangeMic: "XOSL", kind: "INVESTMENT", quoteCcy: "NOK" };
  const sap = { symbol: "SAP", exchangeMic: "XETR", kind: "INVESTMENT", quoteCcy: "EUR" };
  const fund = { symbol: "DUMMY-GLOBAL-INDEKS", name: "Dummy Global Indeks A (NOK fund, manual prices)", kind: "INVESTMENT", quoteCcy: "NOK", quoteMode: "MANUAL" };

  const eqBuy = await trade(ask, "BUY", iso(2022, 3, 10), equinor, 150, 330, 29);
  await api("POST", "/activities", { accountId: ask.id, activityType: "DIVIDEND", activityDate: iso(2023, 5, 25), currency: "NOK", amount: "1110.00", asset: { id: eqBuy.assetId }, needsReview: false });
  await trade(ask, "SELL", iso(2024, 5, 15), { id: eqBuy.assetId }, 150, 305, 29);

  const fBuy = await trade(ask, "BUY", iso(2022, 6, 15), fund, 50, 350);
  await trade(ask, "BUY", iso(2023, 6, 15), { id: fBuy.assetId }, 35, 410);
  await trade(ask, "SELL", iso(2025, 2, 20), { id: fBuy.assetId }, 85, 475);

  const sBuy = await trade(depot, "BUY", iso(2022, 9, 12), sap, 20, 88, 4.9);
  await trade(depot, "SELL", iso(2025, 6, 10), { id: sBuy.assetId }, 20, 255, 4.9);

  // Monthly manual prices for the fund (Norwegian funds are not on Yahoo).
  let price = 340;
  for (const [y, m] of months) {
    if (y < 2022 || (y === 2022 && m < 6) || y > 2025 || (y === 2025 && m > 3)) continue;
    price = Math.round(price * (1 + (rnd() - 0.42) * 0.06) * 100) / 100;
    const ts = `${y}-${String(m).padStart(2, "0")}-15T00:00:00Z`;
    await api("PUT", `/market-data/quotes/${fBuy.assetId}`, {
      id: `${fBuy.assetId}_${ts.slice(0, 10)}`, assetId: fBuy.assetId, timestamp: ts,
      open: String(price), high: String(price), low: String(price), close: String(price), adjclose: String(price),
      volume: "0", currency: "NOK", dataSource: "MANUAL", createdAt: new Date().toISOString(), notes: null,
    });
  }
  console.log(`transfers: ${transfers}; securities: EQNR (NOK), fund (NOK, manual), SAP (EUR)`);

  await api("POST", "/market-data/sync/history", {}).catch((e) => console.log("history sync:", e.message));
  console.log("done");
}

main().catch((e) => { console.error(e); process.exit(1); });
