//! The backup binary on the notebook (US-10, ADR-0005): pulls the whole
//! backup from the app into the backup folder, for borg to back up, by hand
//! or from cron. The app's address, the API key and the folder come from a
//! configuration file, `~/.config/my-money/backup.toml` (under
//! `$XDG_CONFIG_HOME` if set) unless `--config`
//! names another (see [`my_money::backup_folder`]).
//!
//! ```text
//! my-money-backup [--config <file>]
//! ```
//!
//! A successful run prints nothing; a failed one says what failed on
//! stderr and ends with an error status, so cron reports it.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::bail;
use my_money::backup_folder::{self, Config};

const USAGE: &str = "\
usage: my-money-backup [--config <file>]

Pulls the backup from the app into the backup folder. The configuration is
~/.config/my-money/backup.toml (under $XDG_CONFIG_HOME if set) unless
--config names another; see docs/deployment.md.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [flag] if matches!(flag.as_str(), "-h" | "--help" | "help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("my-money-backup: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> anyhow::Result<()> {
    let path = match args {
        [] => backup_folder::default_config_path()?,
        [flag, path] if flag == "--config" => PathBuf::from(path),
        _ => bail!("{USAGE}"),
    };
    let config = Config::read(&path)?;
    backup_folder::pull(&config)?;
    Ok(())
}
