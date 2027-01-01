//! Plays a recorded session on the screen, for demos, pictures and tests.
//!
//! ```text
//! blinkcode-play session.jsonl                    in the terminal, as fast as it happened
//! blinkcode-play session.jsonl --speed 4          four times as fast; 0 is all at once
//! blinkcode-play session.jsonl --svg out.svg      a picture of the end
//! ```

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    process::ExitCode,
    sync::Arc,
    thread,
    time::Duration,
};

use blinkcode_protocol::{Command, Effort, Event, Keep, Secret};
use blinkcode_tui::{
    App, Choice, Code, Connect, Depth, Ended, Ground, HeldBack, Host, Inbox, Input, Key, Model, Options,
    Price, Screen, ServerOrder, SessionReply, SessionWish, Setup, Since, Theme, Trusted, end_by, picture,
    run, run_plain,
};

struct Arguments {
    session: String,
    options: Option<String>,
    svg: Option<String>,
    /// Print the end as text, and don't open the screen.
    text: bool,
    size: (usize, usize),
    ground: Ground,
    speed: f64,
    /// Where to write what the person asked the engine for, one command a line.
    commands: Option<String>,
    /// Open the list of agents before drawing the picture.
    agents: bool,
    /// Type this before drawing the picture.
    typed: String,
    /// Draw the page before the first session instead, from this file.
    page: Option<String>,
    /// What the project would run, from a file.
    held: Option<String>,
    /// What `/diff` shows in a picture, from a file.
    changes: Option<String>,
    /// Servers for `/mcp`, from a file.
    servers: Option<String>,
    /// Those of other tools, from a file.
    more_servers: Option<String>,
    /// Lines in words instead of a screen.
    plain: bool,
    /// In the terminal's own scrollback.
    inline: bool,
    /// The file of earlier prompts.
    history: Option<String>,
    /// Break on purpose at the first command: `drawing` or `other-thread`.
    panic: Option<String>,
}

fn main() -> ExitCode {
    let result = arguments().and_then(|arguments| {
        if let Some(page) = &arguments.page {
            return draw_page(&read(page)?, &arguments).map(|()| ExitCode::SUCCESS);
        }
        let events = read_events(&arguments.session)?;
        let mut app = App::new(read_options(arguments.options.as_deref())?);
        if let Some(path) = &arguments.servers {
            app.set_servers(serde_json::from_str(&read(path)?).map_err(|error| format!("{path}: {error}"))?);
        }
        if let Some(path) = &arguments.held {
            app.hold(serde_json::from_str(&read(path)?).map_err(|error| format!("{path}: {error}"))?);
        }
        if arguments.svg.is_some() || arguments.text {
            return draw(app, events, &arguments).map(|()| ExitCode::SUCCESS);
        }
        play(app, events, &arguments)
    });
    result.unwrap_or_else(|message| {
        // Nothing is left to do when even this can't be written.
        let _ = writeln!(std::io::stderr(), "{message}");
        ExitCode::from(2)
    })
}

fn arguments() -> Result<Arguments, String> {
    let mut out = Arguments {
        session: String::new(),
        options: None,
        svg: None,
        text: false,
        size: (110, 36),
        ground: Ground::DARK,
        speed: 1.0,
        commands: None,
        agents: false,
        typed: String::new(),
        page: None,
        held: None,
        changes: None,
        servers: None,
        more_servers: None,
        plain: false,
        inline: false,
        history: None,
        panic: None,
    };
    let mut rest = std::env::args().skip(1);
    while let Some(argument) = rest.next() {
        let mut value = || rest.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--options" => out.options = Some(value()?),
            "--svg" => out.svg = Some(value()?),
            "--text" => out.text = true,
            "--plain" => out.plain = true,
            "--inline" => out.inline = true,
            "--agents" => out.agents = true,
            "--servers" => out.servers = Some(value()?),
            "--more-servers" => out.more_servers = Some(value()?),
            "--page" => out.page = Some(value()?),
            "--held" => out.held = Some(value()?),
            "--changes" => out.changes = Some(value()?),
            "--type" => out.typed = value()?,
            "--light" => out.ground = Ground::LIGHT,
            "--commands" => out.commands = Some(value()?),
            "--history" => out.history = Some(value()?),
            "--panic" => out.panic = Some(value()?),
            "--speed" => {
                let value = value()?;
                out.speed = value.parse().map_err(|_| format!("--speed {value}: write a number"))?;
            }
            "--size" => {
                let value = value()?;
                let parsed =
                    value.split_once('x').and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)));
                out.size = parsed.ok_or(format!("--size {value}: write it as 110x36"))?;
            }
            _ => out.session = argument,
        }
    }
    if out.session.is_empty() && out.page.is_none() {
        Err("Which session? blinkcode-play session.jsonl".into())
    } else {
        Ok(out)
    }
}

fn read(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))
}

fn read_options(path: Option<&str>) -> Result<Options, String> {
    let Some(path) = path else { return Ok(Options::default()) };
    serde_json::from_str(&read(path)?).map_err(|error| format!("{path}: {error}"))
}

fn read_events(path: &str) -> Result<Vec<Event>, String> {
    read(path)?
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
        .map(|(number, line)| {
            serde_json::from_str(line).map_err(|error| format!("{path} line {}: {error}", number + 1))
        })
        .collect()
}

fn draw(mut app: App, events: Vec<Event>, arguments: &Arguments) -> Result<(), String> {
    events.into_iter().for_each(|event| app.event(event));
    if arguments.agents {
        app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('t')) }));
    }
    ThisFolder.models(&mut |models, more_come| app.set_models(models, more_come));
    app.set_payer(Some("Blink Max".to_owned()));
    app.suggest("how does src/orders.rs work?");
    if let Some(path) = &arguments.changes {
        app.show_changes(&Since::Commit, Ok(Some(read(path)?)));
    }
    if let Some(path) = &arguments.more_servers {
        app.set_more_servers(serde_json::from_str(&read(path)?).map_err(|error| format!("{path}: {error}"))?);
    }
    let mut screen = Screen::new(arguments.size.0, arguments.size.1);
    // Somebody who has read what is there, and then types.
    app.settle_for_picture(&mut screen);
    for letter in arguments.typed.chars() {
        let code = if letter == '\n' { Code::Enter } else { Code::Char(letter) };
        app.input(Input::Key(Key::new(code)));
    }
    app.settle_for_picture(&mut screen);
    write_picture(&screen, arguments)
}

/// The page before the first session.
fn draw_page(page: &str, arguments: &Arguments) -> Result<(), String> {
    let mut connect = Connect::new("~/code/orders", Some("main"), false);
    connect.set(serde_json::from_str(page).map_err(|error| error.to_string())?);
    for (at, letter) in arguments.typed.chars().enumerate() {
        connect.input(Input::Key(Key::new(Code::Char(letter))), at as u64);
    }
    let mut screen = Screen::new(arguments.size.0, arguments.size.1);
    connect.draw(&mut screen);
    write_picture(&screen, arguments)
}

fn write_picture(screen: &Screen, arguments: &Arguments) -> Result<(), String> {
    let theme = Theme::new(Depth::True, Some(arguments.ground));
    let written = match &arguments.svg {
        Some(path) => fs::write(path, picture::svg(screen, &theme)),
        None => std::io::stdout().write_all(screen.text().as_bytes()),
    };
    written.map_err(|error| error.to_string())
}

fn play(app: App, events: Vec<Event>, arguments: &Arguments) -> Result<ExitCode, String> {
    let inbox = Inbox::new();
    let (feed, speed) = (inbox.clone(), arguments.speed);
    // Without a thread nothing is played, and the screen says itself what is wrong.
    let _ = thread::Builder::new().spawn(move || {
        let offset = now().saturating_sub(events.last().map_or(0, |event| event.at));
        let mut before = events.first().map_or(0, |event| event.at);
        for mut event in events {
            if speed > 0.0 {
                let wait = event.at.saturating_sub(before) as f64 / speed;
                thread::sleep(Duration::from_millis(wait as u64));
            }
            before = event.at;
            event.at = if speed > 0.0 { now() } else { event.at + offset };
            feed.send(event);
        }
    });
    let mut log = match &arguments.commands {
        Some(path) => Some(File::create(path).map_err(|error| format!("{path}: {error}"))?),
        None => None,
    };
    let panic = arguments.panic.clone();
    let mut setup = Setup::from_environment();
    setup.history = arguments.history.as_deref().map(Into::into);
    setup.host = Arc::new(ThisFolder);
    setup.inline = arguments.inline;
    let send = |command: Command| {
        match panic.as_deref() {
            Some("drawing") => panic!("broken on purpose, on the drawing thread"),
            Some(_) => drop(thread::spawn(|| panic!("broken on purpose, on another thread"))),
            None => {}
        }
        if let Some(log) = &mut log {
            let line = serde_json::to_string(&command).unwrap_or_default();
            // A demo without its log is still a demo.
            let _ = writeln!(log, "{line}");
        }
    };
    let ended = if arguments.plain {
        run_plain(&inbox, setup.host.as_ref(), Vec::new(), send)
    } else {
        run(app, &setup, &inbox, send)
    };
    match ended.map_err(|error| error.to_string())? {
        Ended::Left => Ok(ExitCode::SUCCESS),
        Ended::Switched { session, .. } => {
            // Nothing is left to do when even this can't be written.
            let _ = writeln!(std::io::stdout(), "switched to {}", session.as_deref().unwrap_or("a new one"));
            Ok(ExitCode::SUCCESS)
        }
        Ended::Elsewhere { .. } => Ok(ExitCode::SUCCESS),
        Ended::Signal(signal) => end_by(signal),
        Ended::Gone => Ok(ExitCode::from(1)),
    }
}

/// Files of the folder it was started in, without looking at ignore files.
struct ThisFolder;

impl Host for ThisFolder {
    fn session(&self, wish: &SessionWish) -> Result<SessionReply, String> {
        match wish {
            SessionWish::Open(session) => Ok(SessionReply::Go(session.clone())),
            _ => Err("There is only a recording here".into()),
        }
    }

    fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        Ok(format!("{name}: {order:?}"))
    }

    fn give_secret(&self, _: &str, given: Option<(Secret, Keep)>) -> Result<(), String> {
        match given {
            Some((value, _)) if value.expose().starts_with("refused") => Err("The session is full".into()),
            _ => Ok(()),
        }
    }

    fn save(&self, _key: &str, _value: &str) -> Result<(), String> {
        Ok(())
    }

    fn sessions(&self, query: &str, _everywhere: bool) -> Vec<Choice> {
        let session = |value: &str, title: &str, detail: &str| Choice {
            value: value.into(),
            label: Some(title.into()),
            detail: detail.into(),
            ..Choice::default()
        };
        let all = [
            session("0198f0a0", "Retry payments that time out", "2 hours ago   $0.41"),
            session("0198e7b1", "Why is the order list slow?", "yesterday   $0.12"),
        ];
        let fits = |choice: &Choice| choice.label.iter().any(|title| title.to_lowercase().contains(query));
        all.into_iter().filter(fits).collect()
    }

    fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        Ok(Trusted { said: format!("{} trusted", which.len()), left: HeldBack::default() })
    }

    fn models(&self, show: &mut dyn FnMut(Vec<Choice>, bool)) {
        let model = |value: &str, name: &str, price: [f64; 3], efforts: &[Effort]| Choice {
            value: value.into(),
            detail: format!("1M context   ${:.2} in, ${:.2} out", price[0], price[2]),
            model: Some(Model {
                name: name.into(),
                id: value.into(),
                window: Some(1_000_000),
                price: Some(Price { read: price[0], cached: price[1], written: price[2] }),
                efforts: efforts.into(),
                about: "sees pictures".into(),
                unavailable: None,
                ..Model::default()
            }),
            ..Choice::default()
        };
        use Effort::{High, Low, Max, Off};
        let known = vec![
            model(
                "deepseek/deepseek-v4.1-flash",
                "DeepSeek V4.1 Flash",
                [0.25, 0.005, 1.0],
                &[Off, Low, High, Max],
            ),
            model("moonshotai/kimi-k3.2-flash", "Kimi K3.2 Flash", [0.3, 0.006, 1.2], &[Low, High, Max]),
            model("moonshotai/kimi-k3.1-pro", "Kimi K3.1 Pro", [2.0, 0.2, 10.0], &[Low, High, Max]),
            model("zai/glm-5.4", "GLM 5.4", [1.4, 0.18, 4.4], &[Off, High, Max]),
        ];
        show(known, false);
    }

    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) -> Vec<String> {
        let mut folders = vec![Path::new(".").to_path_buf()];
        while let Some(folder) = folders.pop() {
            let mut piece = Vec::new();
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(".").unwrap_or(&path).display().to_string().replace('\\', "/");
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    piece.push(format!("{name}/"));
                    folders.push(path);
                } else {
                    piece.push(name);
                }
            }
            if !found(piece) {
                break;
            }
        }
        Vec::new()
    }
}

fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(0)
}
