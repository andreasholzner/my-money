//! The one-time conversion from KMyMoney (US-13 to US-15), run on the
//! notebook, where the KMyMoney file stays:
//!
//! ```text
//! my-money-convert draft   <kmymoney-file> <mapping-file>
//! my-money-convert convert <kmymoney-file> <mapping-file> <app-url>
//! ```
//!
//! `draft` writes a first category mapping to edit; `convert` sends the
//! converted history to the app, with the API key from `MY_MONEY_API_KEY`,
//! and the app replaces all its data with it once it matches the KMyMoney
//! file. Any failure ends with an error status.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, bail};
use my_money::{convert, kmymoney, mapping};

/// Where the command finds the API key, so it is in no shell history.
const API_KEY_ENV_VAR: &str = "MY_MONEY_API_KEY";

const USAGE: &str = "\
usage: my-money-convert draft   <kmymoney-file> <mapping-file>
       my-money-convert convert <kmymoney-file> <mapping-file> <app-url>
The API key comes from MY_MONEY_API_KEY.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(done) => {
            println!("{done}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("my-money-convert: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> anyhow::Result<String> {
    match args {
        [command, kmymoney, mapping] if command == "draft" => {
            draft(Path::new(kmymoney), Path::new(mapping))
        }
        [command, kmymoney, mapping, url] if command == "convert" => {
            let api_key = std::env::var(API_KEY_ENV_VAR)
                .ok()
                .filter(|key| !key.trim().is_empty())
                .with_context(|| format!("{API_KEY_ENV_VAR} is not set"))?;
            convert(Path::new(kmymoney), Path::new(mapping), url, api_key.trim())
        }
        _ => bail!("{USAGE}"),
    }
}

fn draft(kmymoney: &Path, mapping: &Path) -> anyhow::Result<String> {
    // The owner's edits are not to be lost to a second draft.
    if mapping.exists() {
        bail!("{} exists; remove it to draft anew", mapping.display());
    }
    let file = kmymoney::File::read(kmymoney)?;
    std::fs::write(mapping, mapping::draft(&file)?)
        .with_context(|| format!("writing {}", mapping.display()))?;
    Ok(format!(
        "Drafted {}: check the lines marked \"not paired\", then convert.",
        mapping.display()
    ))
}

fn convert(kmymoney: &Path, mapping: &Path, url: &str, api_key: &str) -> anyhow::Result<String> {
    let file = kmymoney::File::read(kmymoney)?;
    let text = std::fs::read_to_string(mapping)
        .with_context(|| format!("reading {}", mapping.display()))?;
    let mapping =
        mapping::Mapping::parse(&text).with_context(|| format!("reading {}", mapping.display()))?;
    let upload = convert::convert(&file, &mapping)?;
    let summary = format!(
        "{} accounts, {} categories, {} securities, {} prices, {} transactions",
        upload.history.accounts.len(),
        upload.history.categories.len(),
        upload.history.securities.len(),
        upload.history.prices.len(),
        upload.history.transactions.len()
    );
    convert::send(url, api_key, &upload)?;
    Ok(format!(
        "The app now holds the converted history: {summary}."
    ))
}
