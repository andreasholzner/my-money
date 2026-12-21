//! The owner's commands on the notebook, where the KMyMoney file and the
//! real statements stay (US-13, US-18–US-29). What they read is set in a
//! configuration file, `my-money.toml` in the current folder unless
//! `--config` names another (see [`my_money::notebook`]); the API key
//! comes from `MY_MONEY_API_KEY`.
//!
//! ```text
//! my-money-convert [--config <file>] draft
//! my-money-convert [--config <file>] convert
//! my-money-convert [--config <file>] check [statements] [documents] [kmymoney]
//! my-money-convert [--config <file>] take-over
//! ```
//!
//! - `draft` writes a first category mapping to edit.
//! - `convert` sends the converted history to the app, which replaces all
//!   its data with it once it matches the KMyMoney file.
//! - `check` runs the local checks, all three unless some are named. It
//!   sends nothing. `statements` and `documents` file the real statements
//!   and bank documents into a ledger of their own, as the app would;
//!   `kmymoney` compares the statements with the KMyMoney file (US-29).
//! - `take-over` sends the pairs the comparison with KMyMoney finds to the
//!   app, which learns from them and takes KMyMoney's categories of
//!   January–March 2025 over (US-29).
//!
//! Any failure, and a check that finds a problem, ends with an error status;
//! the differences from KMyMoney are only listed, as some are known.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use my_money::notebook::{self, Config};
use my_money::{convert, kmymoney, kmymoney_check, local_check, mapping};

/// Where the command finds the API key, so it is in no shell history.
const API_KEY_ENV_VAR: &str = "MY_MONEY_API_KEY";

const USAGE: &str = "\
usage: my-money-convert [--config <file>] <command>

commands:
  draft       write a first category mapping to edit, at the mapping's path
  convert     send the converted history to the app (US-13)
  check [statements] [documents] [kmymoney]
              the local checks, all three unless some are named; nothing is sent:
                statements  file every statement as the app would (US-18–US-27)
                documents   list how every bank document is filed (US-21)
                kmymoney    compare the statements with KMyMoney (US-29)
  take-over   send the pairs found by comparing with KMyMoney to the app (US-29)

The configuration is my-money.toml in the current folder unless --config names
another; see docs/deployment.md. The API key comes from MY_MONEY_API_KEY.";

/// The local checks, in the order they run.
const CHECKS: [&str; 3] = ["statements", "documents", "kmymoney"];

fn main() -> ExitCode {
    quiet_pdf_reader();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(Done::Fine(message)) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Ok(Done::Problems(message)) => {
            eprintln!("my-money-convert: {message}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("my-money-convert: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The PDF reader panics on some broken PDFs. The app catches that and
/// takes the PDF as one it cannot read, but Rust's default hook would
/// still print the panic, as if the command had failed.
fn quiet_pdf_reader() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let in_the_reader = info.location().is_some_and(|location| {
            let file = location.file();
            file.contains("pdf-extract") || file.contains("lopdf")
        });
        if !in_the_reader {
            default(info);
        }
    }));
}

/// How a command ended, short of failing.
enum Done {
    Fine(String),
    /// A check found something wrong.
    Problems(String),
}

fn run(args: &[String]) -> anyhow::Result<Done> {
    let (config, args) = match args {
        [flag, path, rest @ ..] if flag == "--config" => (PathBuf::from(path), rest),
        _ => (PathBuf::from(notebook::DEFAULT_PATH), args),
    };
    let Some((command, args)) = args.split_first() else {
        bail!("{USAGE}");
    };
    if matches!(command.as_str(), "-h" | "--help" | "help") {
        return Ok(Done::Fine(USAGE.to_string()));
    }
    let config = Config::read(&config)?;
    match (command.as_str(), args) {
        ("draft", []) => draft(&config),
        ("convert", []) => convert(&config),
        ("check", checks) => check(&config, checks),
        ("take-over", []) => take_over(&config),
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

fn draft(config: &Config) -> anyhow::Result<Done> {
    let mapping = &config.mapping;
    // The owner's edits are not to be lost to a second draft.
    if mapping.exists() {
        bail!("{} exists; remove it to draft anew", mapping.display());
    }
    let file = kmymoney::File::read(&config.kmymoney)?;
    std::fs::write(mapping, mapping::draft(&file)?)
        .with_context(|| format!("writing {}", mapping.display()))?;
    Ok(Done::Fine(format!(
        "Drafted {}: check the lines marked \"not paired\", then convert.",
        mapping.display()
    )))
}

fn convert(config: &Config) -> anyhow::Result<Done> {
    let url = config.app()?;
    let api_key = api_key()?;
    let file = kmymoney::File::read(&config.kmymoney)?;
    let mapping = mapping_of(&config.mapping)?;
    let upload = convert::convert(&file, &mapping)?;
    let summary = format!(
        "{} accounts, {} categories, {} securities, {} prices, {} transactions",
        upload.history.accounts.len(),
        upload.history.categories.len(),
        upload.history.securities.len(),
        upload.history.prices.len(),
        upload.history.transactions.len()
    );
    convert::send(url, &api_key, &upload)?;
    Ok(Done::Fine(format!(
        "The app now holds the converted history: {summary}."
    )))
}

fn check(config: &Config, named: &[String]) -> anyhow::Result<Done> {
    if let Some(unknown) = named.iter().find(|name| !CHECKS.contains(&name.as_str())) {
        bail!("there is no check {unknown:?}\n\n{USAGE}");
    }
    let runs = |check: &str| named.is_empty() || named.iter().any(|name| name == check);
    let file = kmymoney::File::read(&config.kmymoney)?;
    let mapping = mapping_of(&config.mapping)?;
    let accounts = convert::convert(&file, &mapping)?.history.accounts;
    let runtime = tokio::runtime::Runtime::new()?;
    let mut failed = Vec::new();

    if runs("statements") {
        println!("== The statements, filed as the app would (US-18–US-27)");
        let pdfs = notebook::pdfs_in(&config.statements)?;
        let report = runtime.block_on(local_check::statements(accounts.clone(), &pdfs))?;
        print!("{}", report.text());
        if !report.problems.is_empty() {
            failed.push("statements");
        }
    }
    if runs("documents") {
        println!("== The bank documents, and how they are filed (US-21)");
        let pdfs = notebook::pdfs_in(&config.documents)?;
        let report = runtime.block_on(local_check::documents(accounts.clone(), &pdfs))?;
        print!("{}", report.text());
        if !report.problems.is_empty() {
            failed.push("documents");
        }
    }
    if runs("kmymoney") {
        println!("== The statements compared with KMyMoney (US-29)");
        let (check, statements, others) = compare(config, &file, &mapping)?;
        print!("{}", kmymoney_check::report(&check));
        println!(
            "{statements} statements read, {others} other PDFs left aside, {} pairs found.",
            check.pairs.pairs.len()
        );
    }

    Ok(if failed.is_empty() {
        Done::Fine("The checks found no problem.".into())
    } else {
        Done::Problems(format!(
            "problems found by the check of the {}",
            failed.join(" and the ")
        ))
    })
}

/// The comparison of the statements with KMyMoney; how many statements it
/// read and how many other PDFs it left aside.
fn compare(
    config: &Config,
    file: &kmymoney::File,
    mapping: &mapping::Mapping,
) -> anyhow::Result<(kmymoney_check::Check, usize, usize)> {
    let pdfs = notebook::pdfs_in(&config.statements)?;
    let (statements, others) = kmymoney_check::read(&pdfs)?;
    let check = kmymoney_check::check(file, mapping, &statements)?;
    Ok((check, statements.len(), others))
}

fn take_over(config: &Config) -> anyhow::Result<Done> {
    let url = config.app()?;
    let api_key = api_key()?;
    let file = kmymoney::File::read(&config.kmymoney)?;
    let mapping = mapping_of(&config.mapping)?;
    let (check, _, _) = compare(config, &file, &mapping)?;
    let taken = kmymoney_check::send(url, &api_key, &check.pairs)?;
    Ok(Done::Fine(format!(
        "The app keeps {} pairs to learn from. It took KMyMoney's category over onto {} \
         transactions, left {} the owner categorized, and found no imported transaction for {} \
         more.",
        taken.kept, taken.taken_over, taken.set_by_the_owner, taken.not_in_ledger
    )))
}
