use my_money::{
    auth::Auth,
    config,
    exchange_rate::{ExchangeRates, NorgesBank},
    http,
    ledger::Ledger,
    online_price::{OnlinePrices, YahooFinance},
    versions::{GitHub, Versions},
};
use my_money_types::Version;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "my_money=info".into()),
        )
        .init();
    // A broken PDF uploaded is one the app cannot read, not a panic to log.
    my_money::pdf_reader::quiet();

    let addr = config::bind_addr()?;
    let password = config::password()?;
    let ledger = Ledger::open(&config::data_dir())
        .await?
        .with_exchange_rates(ExchangeRates::new(NorgesBank::new(
            &config::norges_bank_api(),
        )))
        .with_online_prices(OnlinePrices::new(YahooFinance::new(
            &config::yahoo_finance_api(),
        )));
    // Statements filed before their importer came, or since the last
    // conversion, are read from the archive now (US-23), and every document
    // is put where it belongs: a change with nothing in it.
    if let Err(error) = ledger.change(async |_| Ok(())).await {
        tracing::error!("Reading the statements in the archive failed: {error:#}");
    }
    let spa_dir = config::spa_dir();
    if !spa_dir.join("index.html").is_file() {
        tracing::warn!(
            "No app in {}: build it with `dx build --release` in crates/ui, or set {}",
            spa_dir.display(),
            config::SPA_DIR_ENV_VAR
        );
    }

    let deployed = Version::built();
    match &deployed {
        Some(version) => tracing::info!("my-money at {} of {}", version.short(), version.date),
        None => tracing::info!("my-money built without its version"),
    }
    let versions = Versions::new(
        deployed,
        GitHub::new(&config::github_api(), config::GITHUB_REPOSITORY),
    );
    versions.compare_soon();

    // Bound only once the ledger is open and migrated: on Fly.io the TCP
    // check then means a finished boot, and a release that cannot boot fails
    // its deployment.
    let listener = TcpListener::bind(addr).await?;
    tracing::info!("my-money listening on http://{}", listener.local_addr()?);
    axum::serve(
        listener,
        http::router(
            ledger.clone(),
            Auth::new(ledger.clone(), password),
            versions,
            spa_dir,
        ),
    )
    .with_graceful_shutdown(stop_signal())
    .await?;

    ledger.close().await?;
    tracing::info!("my-money stopped");
    Ok(())
}

/// Resolves on SIGTERM, which Fly.io sends when it stops an idle machine
/// (`kill_signal` in fly.toml), or SIGINT (Ctrl-C). The server then stops
/// accepting, finishes the requests in flight, and `main` closes the ledger.
async fn stop_signal() {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate()).expect("SIGTERM handler");
    let mut interrupt = signal(SignalKind::interrupt()).expect("SIGINT handler");
    tokio::select! {
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    tracing::info!("Stop signal received; finishing requests in flight");
}
