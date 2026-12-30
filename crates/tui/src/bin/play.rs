//! Plays a recorded session on the screen, for demos, pictures and tests.
//!
//! `blinkcode-play session.jsonl --size 110x36 --svg out.svg --light`

use std::{fs, io::Write, process::ExitCode};

use blinkcode_protocol::Event;
use blinkcode_tui::{App, Depth, Ground, Options, Screen, Theme, picture};

struct Arguments {
    session: String,
    options: Option<String>,
    svg: Option<String>,
    size: (usize, usize),
    ground: Ground,
}

fn main() -> ExitCode {
    match arguments().and_then(|arguments| play(&arguments)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing is left to do when even this can't be written.
            let _ = writeln!(std::io::stderr(), "{message}");
            ExitCode::from(2)
        }
    }
}

fn arguments() -> Result<Arguments, String> {
    let mut session = None;
    let (mut options, mut svg, mut size, mut ground) = (None, None, (110, 36), Ground::DARK);
    let mut rest = std::env::args().skip(1);
    while let Some(argument) = rest.next() {
        let mut value = || rest.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--options" => options = Some(value()?),
            "--svg" => svg = Some(value()?),
            "--size" => {
                let value = value()?;
                let parsed =
                    value.split_once('x').and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)));
                size = parsed.ok_or(format!("--size {value}: write it as 110x36"))?;
            }
            "--light" => ground = Ground::LIGHT,
            _ => session = Some(argument),
        }
    }
    let session = session.ok_or("Which session? blinkcode-play session.jsonl")?;
    Ok(Arguments { session, options, svg, size, ground })
}

fn play(arguments: &Arguments) -> Result<(), String> {
    let read = |path: &str| fs::read_to_string(path).map_err(|error| format!("{path}: {error}"));
    let options: Options = match &arguments.options {
        Some(path) => serde_json::from_str(&read(path)?).map_err(|error| format!("{path}: {error}"))?,
        None => Options::default(),
    };
    let mut app = App::new(options);
    for (number, line) in read(&arguments.session)?.lines().enumerate().filter(|(_, line)| !line.is_empty()) {
        let event: Event = serde_json::from_str(line)
            .map_err(|error| format!("{} line {}: {error}", arguments.session, number + 1))?;
        app.event(event);
    }
    let mut screen = Screen::new(arguments.size.0, arguments.size.1);
    app.settle_for_picture(&mut screen);
    let theme = Theme::new(Depth::True, Some(arguments.ground));
    let written = match &arguments.svg {
        Some(path) => fs::write(path, picture::svg(&screen, &theme)),
        None => std::io::stdout().write_all(screen.text().as_bytes()),
    };
    written.map_err(|error| error.to_string())
}
