//! `homecloud-sync`: keeps a folder the same as one in HomeCloud.

use std::process::ExitCode;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use homecloud_sync::{Options, Report, Sync};

const HELP: &str = "\
Keeps a folder on this computer the same as one in HomeCloud.

    homecloud-sync <folder> <address> --name <your name> [options]

The address is the one shown in More > Network drive, with the library and any
folder in it: https://home.example/dav/Home/Documents

The device password is read from HOMECLOUD_SYNC_PASSWORD, or from a file with
--password-file. It is never taken on the command line, where other programs
could see it.

    --password-file <file>   the device password, on a line of its own
    --every <seconds>        how often to look for changes (default 60)
    --once                   sync once and stop
    --computer <name>        what to call this computer on kept copies
    --allow-deletes          go ahead even if most files would be removed
";

struct Command {
    options: Options,
    every: Option<Duration>,
}

fn command() -> Result<Option<Command>> {
    let mut plain = Vec::new();
    let (mut name, mut password_file, mut computer) = (None, None, None);
    let (mut every, mut once, mut allow_deletes) = (60u64, false, false);
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .with_context(|| format!("{argument} needs a value"))
        };
        match argument.as_str() {
            "-h" | "--help" => return Ok(None),
            "--name" => name = Some(value()?),
            "--password-file" => password_file = Some(value()?),
            "--computer" => computer = Some(value()?),
            "--every" => {
                every = value()?
                    .parse()
                    .context("--every needs a number of seconds")?
            }
            "--once" => once = true,
            "--allow-deletes" => allow_deletes = true,
            other if other.starts_with('-') => bail!("{other} is not an option; see --help"),
            _ => plain.push(argument),
        }
    }
    let [folder, address] = <[String; 2]>::try_from(plain)
        .map_err(|_| anyhow::anyhow!("a folder and an address are needed; see --help"))?;
    let password = match password_file {
        Some(file) => std::fs::read_to_string(&file)
            .with_context(|| format!("cannot read {file}"))?
            .trim()
            .to_owned(),
        None => std::env::var("HOMECLOUD_SYNC_PASSWORD")
            .context("set HOMECLOUD_SYNC_PASSWORD, or use --password-file")?,
    };
    let computer = computer
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "another computer".to_owned());

    Ok(Some(Command {
        options: Options {
            folder: folder.into(),
            address,
            name: name.context("--name is needed: the name you sign in to HomeCloud with")?,
            password,
            computer,
            allow_deletes,
        },
        every: (!once).then(|| Duration::from_secs(every.max(5))),
    }))
}

fn tell(report: &Report) {
    if report.uploaded + report.downloaded + report.deleted > 0 {
        println!(
            "{} sent, {} received, {} removed",
            report.uploaded, report.downloaded, report.deleted
        );
    }
    for copy in &report.conflicts {
        println!("changed in both places, so both are kept: {copy}");
    }
    for (path, why) in &report.held {
        println!("left alone: {path} ({why})");
    }
    for (path, why) in &report.failed {
        eprintln!("not synced, will try again: {path} ({why})");
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let command = match command() {
        Ok(Some(command)) => command,
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error:#}");
            return ExitCode::from(2);
        }
    };
    let mut sync = match Sync::open(command.options) {
        Ok(sync) => sync,
        Err(error) => {
            eprintln!("{error:#}");
            return ExitCode::FAILURE;
        }
    };

    let mut last = Report::default();
    loop {
        let ok = match sync.run().await {
            Ok(report) => {
                // The same thing left alone every minute is said once.
                let news = report.uploaded + report.downloaded + report.deleted > 0
                    || report.held != last.held
                    || report.failed != last.failed;
                if news {
                    tell(&report);
                }
                let ok = report.failed.is_empty();
                last = report;
                ok
            }
            Err(error) => {
                eprintln!("{error:#}");
                false
            }
        };
        let Some(every) = command.every else {
            return if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        };
        tokio::time::sleep(every).await;
    }
}
