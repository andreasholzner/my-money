//! The rehearsal before a deploy (`scripts/deploy.sh`, see
//! [`my_money::rehearsal`]): this build's migrations run on a copy of the
//! deployed ledger, pulled with the backup binary's configuration (its app
//! and API key; its folder is not touched).
//!
//! ```text
//! my-money-rehearse [--config <file>]
//! ```
//!
//! Says on stdout what ran; a failure says what failed on stderr and ends
//! with an error status, which refuses the deploy.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::bail;
use my_money::backup_folder::{self, Config};

const USAGE: &str = "\
usage: my-money-rehearse [--config <file>]

Runs this build's migrations on a copy of the deployed ledger, pulled with
the backup binary's configuration: ~/.config/my-money/backup.toml (under
$XDG_CONFIG_HOME if set) unless --config names another; see
docs/deployment.md.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [flag] if matches!(flag.as_str(), "-h" | "--help" | "help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("my-money-rehearse: {error:#}");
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
    println!(
        "{} ({})",
        my_money::rehearsal::rehearse(&config)?,
        config.app
    );
    Ok(())
}
