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
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use blinkcode_protocol::{Command, Event};
use blinkcode_tui::{
    App, Choice, Code, Depth, Ended, Ground, HeldBack, Host, Inbox, Input, Key, Opened, Opener, Options,
    Screen, ServerOrder, SessionReply, SessionWish, Setup, Since, Theme, Trusted, end_by, picture, run,
    run_plain,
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
    /// What the project would run, from a file.
    held: Option<String>,
    /// Servers for `/mcp`, from a file.
    servers: Option<String>,
    /// What `/diff` shows in a picture, from a file.
    changes: Option<String>,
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
        held: None,
        servers: None,
        changes: None,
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
    if out.session.is_empty() { Err("Which session? blinkcode-play session.jsonl".into()) } else { Ok(out) }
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
    app.set_models(ThisFolder.models());
    if let Some(path) = &arguments.changes {
        app.show_changes(&Since::Commit, Ok(read(path)?));
    }
    for letter in arguments.typed.chars() {
        let code = if letter == '\n' { Code::Enter } else { Code::Char(letter) };
        app.input(Input::Key(Key::new(code)));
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

fn play(app: App, events: Vec<Event>, arguments: &Arguments) -> Result<ExitCode, String> {
    let inbox = Inbox::new();
    let (feed, speed) = (inbox.clone(), arguments.speed);
    thread::spawn(move || {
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
    let log = match &arguments.commands {
        Some(path) => Some(File::create(path).map_err(|error| format!("{path}: {error}"))?),
        None => None,
    };
    let mut setup = Setup::from_environment();
    setup.history = arguments.history.as_deref().map(Into::into);
    setup.inline = arguments.inline;
    let log = Arc::new(Mutex::new(log));
    let send = taker(&log, arguments.panic.clone());
    let ended = if arguments.plain {
        run_plain(&inbox, Vec::new(), send)
    } else {
        let first = Opened { app, host: Arc::new(ThisFolder), send: Box::new(send) };
        run(first, &setup, &inbox, &mut Empty(log))
    };
    match ended.map_err(|error| error.to_string())? {
        Ended::Left => Ok(ExitCode::SUCCESS),
        Ended::Signal(signal) => end_by(signal),
        Ended::Gone => Ok(ExitCode::from(1)),
    }
}

type Log = Arc<Mutex<Option<File>>>;

fn write(log: &Log, line: &str) {
    if let Some(log) = &mut *log.lock().unwrap_or_else(PoisonError::into_inner) {
        // A demo without its log is still a demo.
        let _ = writeln!(log, "{line}");
    }
}

fn taker(log: &Log, panic: Option<String>) -> impl FnMut(Command) + use<> {
    let log = Arc::clone(log);
    move |command: Command| {
        match panic.as_deref() {
            Some("drawing") => panic!("broken on purpose, on the drawing thread"),
            Some(_) => drop(thread::spawn(|| panic!("broken on purpose, on another thread"))),
            None => {}
        }
        write(&log, &serde_json::to_string(&command).unwrap_or_default());
    }
}

/// Opens every session as an empty one, and writes down which one it should have been.
struct Empty(Log);

impl Opener for Empty {
    fn open(&mut self, id: Option<String>, _: Inbox) -> Option<Opened> {
        write(&self.0, &serde_json::json!({"type": "open", "id": id}).to_string());
        let send = Box::new(taker(&self.0, None));
        Some(Opened { app: App::new(Options::default()), host: Arc::new(ThisFolder), send })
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

    fn save(&self, _key: &str, _value: &str) -> Result<(), String> {
        Ok(())
    }

    fn sessions(&self, query: &str) -> Vec<Choice> {
        let session = |value: &str, title: &str, detail: &str| Choice {
            value: value.into(),
            label: Some(title.into()),
            detail: detail.into(),
            is_blind: false,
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

    fn models(&self) -> Vec<Choice> {
        let model = |value: &str, detail: &str| Choice {
            value: value.into(),
            label: None,
            detail: detail.into(),
            is_blind: false,
        };
        vec![
            model("deepseek/deepseek-v4.1-flash", "1M context   $0.25 in, $1.00 out"),
            model("moonshotai/kimi-k3.2-flash", "1M context   $0.30 in, $1.20 out"),
            model("zai/glm-5.4", "1M context   $1.40 in, $4.40 out"),
        ]
    }

    fn files(&self, found: &mut dyn FnMut(Vec<String>) -> bool) {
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
                return;
            }
        }
    }
}

fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(0)
}
