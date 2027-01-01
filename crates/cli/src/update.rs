//! `blinkcode update`: tells about a new version, installs it after a yes, and goes back.

use std::io::{self, IsTerminal};

use blinkcode_config::{Channel as Follow, Config};
use blinkcode_net::{Net, Settings};
use blinkcode_update::{
    Changed, Channel, How, Releases, Rules, Updater, Version, install_method, this_version,
};

use crate::{
    account::{self, Failure, Here},
    exit::Exit,
    out,
};

#[derive(clap::Args)]
pub struct Arguments {
    /// Check for updates without installing
    #[arg(long)]
    check: bool,
    /// Install without asking
    #[arg(long, short = 'y')]
    yes: bool,
    /// Install exactly this version, newer or older
    #[arg(long, value_name = "VERSION", conflicts_with = "check")]
    to: Option<String>,
    /// Restore the previous version
    #[arg(long, conflicts_with_all = ["check", "to", "yes"])]
    back: bool,
}

pub fn run(arguments: Arguments) -> Exit {
    account::run(|here| update(here, arguments))
}

async fn update(here: Here, arguments: Arguments) -> Result<Exit, Failure> {
    let updater = updater(&here)?;
    if arguments.back {
        let done = updater.go_back().await?;
        installed(&done);
        return Ok(Exit::Done);
    }
    let current = this_version();
    let version = match arguments.to.as_deref() {
        Some(text) => version(text, "--to")?,
        None => match updater.check().await? {
            Some(offer) => {
                out::line(&format!("Blink Code {} is available. You have {current}.", offer.version));
                out::line(&format!("What changed: {}", offer.notes));
                offer.version
            }
            None => {
                out::line(&format!("Blink Code {current} is up to date for your settings"));
                return Ok(Exit::Done);
            }
        },
    };
    if arguments.check {
        return Ok(Exit::Done);
    }
    if let Some((name, command)) = updater.how().command(&version) {
        out::advice(&format!("Blink Code was installed with {name}. To update, run `{command}`."));
        return Ok(Exit::Done);
    }
    if !arguments.yes && !agreed(&version)? {
        out::note("Nothing changed. Run `blinkcode update --yes` to install without confirmation.");
        return Ok(Exit::Done);
    }
    let shows = io::stderr().is_terminal();
    let last = std::cell::Cell::new(u64::MAX);
    let done = updater
        .install(&version, |bytes, size| {
            let percent = size.filter(|size| *size > 0).map(|size| bytes * 100 / size);
            let step = percent.unwrap_or(bytes / 1_000_000);
            if shows && last.replace(step) != step {
                let unit = if percent.is_some() { "%" } else { " MB" };
                out::over(&format!("Downloading {step}{unit}"));
            }
        })
        .await;
    if shows {
        out::over("");
    }
    installed(&done?);
    out::advice("Restore the previous version with `blinkcode update --back`");
    Ok(Exit::Done)
}

fn installed(done: &Changed) {
    out::line(&format!("Installed {} in place of {}. Restart Blink Code to use it.", done.to, done.from));
}

/// Only a clear yes counts, and only from a person: a script has `--yes`.
fn agreed(version: &Version) -> io::Result<bool> {
    if !io::stdin().is_terminal() {
        return Ok(false);
    }
    out::ask(&format!("Install {version} now? [y/N] "))
}

fn updater(here: &Here) -> Result<Updater, Failure> {
    let net = Net::new(Settings::from_env());
    let program = std::env::current_exe()?;
    let real = program.canonicalize().unwrap_or_else(|_| program.clone());
    let releases = match (here.environment.get("BLINKCODE_RELEASES_URL"), install_method(&real)) {
        (None, How::Package(_, _, name)) => {
            // npm hands its settings to what it starts, and people set this one by hand, too.
            let names = ["npm_config_registry", "NPM_CONFIG_REGISTRY"];
            let own = names.iter().find_map(|name| here.environment.get(name)?.parse().ok());
            Releases::on_npm(net, name, own.as_ref())
                .ok_or_else(|| Failure::new("Invalid npm registry URL", Exit::Usage))?
        }
        (None, _) => Releases::on_github(net),
        (Some(text), _) => {
            url::Url::parse(text).ok().and_then(|address| Releases::at(net, &address)).ok_or_else(|| {
                Failure::new(format!("Invalid URL in BLINKCODE_RELEASES_URL: {text}"), Exit::Usage)
            })?
        }
    };
    let folder = here.config.paths().data.join("update");
    Ok(Updater::new(releases, rules(&here.config)?, folder, program))
}

/// The person's settings, and the strictest of the company's limits.
fn rules(config: &Config) -> Result<Rules, Failure> {
    let updates = &config.settings().updates;
    let mut rules = Rules {
        channel: match updates.channel.unwrap_or_default() {
            Follow::Stable => Channel::Stable,
            Follow::Latest => Channel::Latest,
        },
        pin: updates
            .version
            .as_deref()
            .map(|text| version(text, "`updates.version` in your settings"))
            .transpose()?,
        forbidden: config.policy().no_updates(),
        ..Rules::default()
    };
    for source in config.policy().sources() {
        let limits = &source.policy.versions;
        let read =
            |text: &Option<String>| text.as_deref().map(|text| version(text, &source.name)).transpose();
        if let Some(least) = read(&limits.minimum)? {
            rules.minimum = Some(rules.minimum.map_or(least.clone(), |other| other.max(least)));
        }
        if let Some(most) = read(&limits.maximum)? {
            rules.maximum = Some(rules.maximum.map_or(most.clone(), |other| other.min(most)));
        }
    }
    Ok(rules)
}

fn version(text: &str, place: &str) -> Result<Version, Failure> {
    let number = text.trim().trim_start_matches('v');
    Version::parse(number).map_err(|_| {
        Failure::new(
            format!("{place}: \"{text}\" isn't a valid version. Use a version like 0.4.2."),
            Exit::Usage,
        )
    })
}
