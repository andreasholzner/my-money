//! The owner's commands on the notebook, where the KMyMoney file and the
//! real statements stay (US-13, US-18–US-29). What they read is set in a
//! configuration file, `my-money.toml` in the current folder unless
//! `--config` names another (see [`my_money::notebook`]); the API key
//! comes from `MY_MONEY_API_KEY`.
//!
//! ```text
//! my-money-convert [--config <file>] draft
//! my-money-convert [--config <file>] convert
//! my-money-convert [--config <file>] check [statements] [documents] [kmymoney] [vps] [union]
//! my-money-convert [--config <file>] take-over
//! ```
//!
//! - `draft` writes a first category mapping to edit.
//! - `convert` sends the converted history to the app, which replaces all
//!   its data with it once it matches the KMyMoney file.
//! - `check` runs the local checks, all five unless some are named. It
//!   sends nothing. `statements` and `documents` file the real statements
//!   and bank documents into a ledger of their own, as the app would;
//!   `kmymoney` compares the statements with the KMyMoney file (US-29), of
//!   every bank the app recognizes (US-63); `vps` compares VPS's documents
//!   of the ASK's shares up to 2024 with it (US-55), `union` Union
//!   Investment's yearly statements up to 2024 (US-56).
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
use my_money::{convert, kmymoney, kmymoney_check, local_check, mapping, union_check, vps_check};

/// Where the command finds the API key, so it is in no shell history.
const API_KEY_ENV_VAR: &str = "MY_MONEY_API_KEY";

const USAGE: &str = "\
usage: my-money-convert [--config <file>] <command>

commands:
  draft       write a first category mapping to edit, at the mapping's path
  convert     send the converted history to the app (US-13)
  check [statements] [documents] [kmymoney] [vps] [union]
              the local checks, all five unless some are named; nothing is sent:
                statements  file every statement as the app would (US-18–US-27)
                documents   list how every bank document is filed, zips too (US-21, US-91)
                kmymoney    compare the statements with KMyMoney (US-29, US-63)
                vps         compare VPS's documents up to 2024 with KMyMoney (US-55)
                union       compare Union Investment's statements up to 2024 with KMyMoney (US-56)
  take-over   send the pairs found by comparing with KMyMoney to the app (US-29)

The configuration is my-money.toml in the current folder unless --config names
another; see docs/deployment.md. The API key comes from MY_MONEY_API_KEY.";

/// The local checks, in the order they run.
const CHECKS: [&str; 5] = ["statements", "documents", "kmymoney", "vps", "union"];

fn main() -> ExitCode {
    my_money::pdf_reader::quiet();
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
    let history = convert::convert(&file, &mapping)?.history;
    let accounts = history.accounts.clone();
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
        let files = notebook::uploads_in(&config.documents)?;
        let report = runtime.block_on(local_check::documents(accounts.clone(), &files))?;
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
    if runs("vps") {
        println!("== VPS's documents up to 2024 compared with KMyMoney (US-55)");
        let pdfs = notebook::pdfs_in(&config.documents)?;
        let (documents, not_read) = vps_check::read(&pdfs)?;
        let mut check = vps_check::check(&history, &documents);
        check.not_read = not_read;
        print!("{}", vps_check::report(&check));
    }
    if runs("union") {
        println!("== Union Investment's statements up to 2024 compared with KMyMoney (US-56)");
        let pdfs = notebook::pdfs_in(&config.documents)?;
        let (documents, not_read) = union_check::read(&pdfs)?;
        let mut check = union_check::check(&history, &documents);
        check.not_read = not_read;
        print!("{}", union_check::report(&check));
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
