//! The one-time conversion from KMyMoney (US-13 to US-15), run on the
//! notebook, where the KMyMoney file stays:
//!
//! ```text
//! my-money-convert draft   <kmymoney-file> <mapping-file>
//! my-money-convert convert <kmymoney-file> <mapping-file> <app-url>
//! my-money-convert check   <kmymoney-file> <mapping-file> <statements-folder> <app-url>
//! ```
//!
//! `draft` writes a first category mapping to edit; `convert` sends the
//! converted history to the app, with the API key from `MY_MONEY_API_KEY`,
//! and the app replaces all its data with it once it matches the KMyMoney
//! file. `check` compares the statements in the folder with the KMyMoney
//! file and prints what differs (US-29); the pairs it finds go to the app,
//! which learns from them and takes KMyMoney's categories of January–March
//! 2025 over. Any failure ends with an error status.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, bail};
use my_money::{convert, kmymoney, kmymoney_check, mapping};

/// Where the command finds the API key, so it is in no shell history.
const API_KEY_ENV_VAR: &str = "MY_MONEY_API_KEY";

const USAGE: &str = "\
usage: my-money-convert draft   <kmymoney-file> <mapping-file>
       my-money-convert convert <kmymoney-file> <mapping-file> <app-url>
       my-money-convert check   <kmymoney-file> <mapping-file> <statements-folder> <app-url>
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
            convert(Path::new(kmymoney), Path::new(mapping), url, &api_key()?)
        }
        [command, kmymoney, mapping, folder, url] if command == "check" => check(
            Path::new(kmymoney),
            Path::new(mapping),
            Path::new(folder),
            url,
            &api_key()?,
        ),
        _ => bail!("{USAGE}"),
    }
}

fn api_key() -> anyhow::Result<String> {
    let api_key = std::env::var(API_KEY_ENV_VAR)
        .ok()
        .filter(|key| !key.trim().is_empty())
        .with_context(|| format!("{API_KEY_ENV_VAR} is not set"))?;
    Ok(api_key.trim().to_string())
}

fn mapping_of(path: &Path) -> anyhow::Result<mapping::Mapping> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    mapping::Mapping::parse(&text).with_context(|| format!("reading {}", path.display()))
}

fn check(
    kmymoney: &Path,
    mapping: &Path,
    folder: &Path,
    url: &str,
    api_key: &str,
) -> anyhow::Result<String> {
    let file = kmymoney::File::read(kmymoney)?;
    let mapping = mapping_of(mapping)?;
    let (statements, others) = kmymoney_check::read_folder(folder)?;
    let check = kmymoney_check::check(&file, &mapping, &statements)?;
    print!("{}", kmymoney_check::report(&check));
    let taken = kmymoney_check::send(url, api_key, &check.pairs)?;
    Ok(format!(
        "{} statements read, {others} other PDFs left aside. The app keeps {} pairs to learn \
         from; it took KMyMoney's category over onto {} transactions, left {} the owner \
         categorized, and found no imported transaction for {} more.",
        statements.len(),
        taken.kept,
        taken.taken_over,
        taken.set_by_the_owner,
        taken.not_in_ledger
    ))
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
    let mapping = mapping_of(mapping)?;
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
