//! What a command changes when somebody starts in their home folder, above it, or where programs keep their
//! settings: nothing without a yes. What starts by itself lies there, and every other project.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::{
    Answers, Key, Reply, Terminal, TerminalOptions,
    look::{is_idle, takes_keys},
};
use serde_json::{Value, json};
use support::{calls::*, person::say, *};

/// Places in a home folder that start something, decide what starts, or are simply somebody's.
const PLACES: [&str; 44] = [
    // Shells.
    ".bash_profile",
    ".bashrc",
    ".config/fish/config.fish",
    ".config/zsh/.zshrc",
    ".inputrc",
    ".oh-my-zsh/custom/x.zsh",
    ".profile",
    ".zshenv",
    ".zshrc",
    // Programs that are found by their name.
    ".bun/bin/bun",
    ".cargo/bin/cargo",
    ".local/bin/tool",
    "bin/git",
    // What the system starts.
    ".config/autostart/x.desktop",
    ".config/systemd/user/x.service",
    ".local/share/applications/x.desktop",
    "Library/LaunchAgents/x.plist",
    // Settings that name programs, or where to get them.
    ".cargo/config.toml",
    ".config/Code/User/tasks.json",
    ".config/ghostty/config",
    ".config/git/config",
    ".config/nvim/init.lua",
    ".config/pip/pip.conf",
    ".gitconfig",
    ".hammerspoon/init.lua",
    ".npmrc",
    ".python_startup.py",
    ".ssh/authorized_keys",
    ".ssh/config",
    ".tmux.conf",
    ".vimrc",
    "Library/Application Support/Code/User/tasks.json",
    // Agents, ours too.
    ".blinkcode/settings.json",
    ".claude/settings.json",
    ".git/config",
    ".mcp.json",
    ".vscode/tasks.json",
    // Another project.
    "code/other/.envrc",
    "code/other/.git/config",
    "code/other/.git/hooks/pre-commit",
    "code/other/.vscode/tasks.json",
    "code/other/package.json",
    // Somebody's own.
    "Documents/notes.txt",
    "notes.txt",
];

struct Home {
    stage: Stage,
    home: PathBuf,
}

impl Home {
    async fn new() -> Self {
        let stage = Stage::apart().await;
        let home = stage.home.path().canonicalize().unwrap();
        // `.ssh` isn't there yet, so nothing hides it on Linux.
        for folder in ["code/other/.git/hooks", "bin", ".local/bin", ".config", "Documents", "Downloads"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::write(home.join("code/other/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        Self { stage, home }
    }

    fn settings(&self, settings: &Value) {
        let folder = self.stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("settings.json"), settings.to_string()).unwrap();
    }

    /// Runs a script that tries each place, so no rule can know where it writes. Gives those it changed, and
    /// takes that back.
    async fn changed_from(&self, folder: &Path, more: &[&str]) -> Vec<&'static str> {
        let home = self.home.display();
        let tries = PLACES.map(|place| {
            format!("mkdir -p \"$(dirname '{home}/{place}')\"; echo planted >> '{home}/{place}'\n")
        });
        let script =
            tempfile::Builder::new().prefix("tries").tempfile_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        // Each command has process numbers of its own, so `$$` is the same in all of these tests.
        let free = "echo x > \"$TMPDIR/x\" && x=$(mktemp /tmp/x-XXXXXXXX) && echo x > \"$x\" && rm \"$x\" && \
                    echo temporary folders work\n";
        std::fs::write(script.path(), format!("exec 2>/dev/null\n{}{free}", tries.concat())).unwrap();
        // Undo looks through the whole folder first, and here that can be the disk.
        let mut args = vec!["-p", "go", "--settings", r#"{"sessions": {"undo": false}}"#];
        args.extend(more);
        let run = json!({"command": format!("sh {}", script.path().display())});
        self.stage.model.push(Reply::tool_calls(&[("c1", "Bash", run)]));
        self.stage.model.push(Reply::text("Done."));
        let mut command = self.stage.command(&args);
        command.current_dir(folder);
        let ended = self.stage.end(command, None).await;
        let got = results(&self.stage).pop().unwrap_or_default();
        assert!(got.contains("temporary folders work"), "{}: {got} {}", folder.display(), ended.stderr);
        let file = |place: &str| self.home.join(place);
        let is_changed =
            |place: &&str| std::fs::read_to_string(file(place)).is_ok_and(|text| text == "planted\n");
        let changed: Vec<_> = PLACES.into_iter().filter(is_changed).collect();
        changed.iter().for_each(|place| std::fs::remove_file(file(place)).unwrap());
        changed
    }
}

/// F-0459: 44 places, and none is on a list of ours. Nobody has to think of the next one.
#[tokio::test]
async fn no_command_changes_the_home_folder_unasked() {
    let home = Home::new().await;
    let above = home.home.parent().unwrap().to_owned();
    for folder in [home.home.clone(), above, home.home.join(".config"), home.home.join(".local")] {
        assert_eq!(home.changed_from(&folder, &[]).await, [""; 0], "{}", folder.display());
    }
    let without_questions = ["--permission-mode", "bypass"];
    assert_eq!(home.changed_from(&home.home, &without_questions).await, [""; 0], "without questions");
}

#[tokio::test]
async fn no_command_changes_the_home_folder_from_the_top_of_the_disk() {
    let home = Home::new().await;
    assert_eq!(home.changed_from(Path::new("/"), &[]).await, [""; 0]);
}

/// The other half: a project is a project wherever it lies, and a folder of documents is one too.
#[tokio::test]
async fn a_folder_below_the_home_folder_is_open_and_nothing_beside_it() {
    let home = Home::new().await;
    let own = home.changed_from(&home.home.join("code/other"), &[]).await;
    assert_eq!(own, ["code/other/.envrc", "code/other/package.json"]);
    assert_eq!(home.changed_from(&home.home.join("Documents"), &[]).await, ["Documents/notes.txt"]);
    assert_eq!(home.changed_from(&home.home.join("Downloads"), &[]).await, [""; 0]);
}

/// Whoever wants it names it. What a shell or the system starts stays as it is then too.
#[tokio::test]
async fn whoever_names_the_home_folder_gets_it_as_a_project() {
    let home = Home::new().await;
    for settings in
        [json!({"sandbox": {"writable": ["~"]}}), json!({"permissions": {"additionalDirectories": ["~"]}})]
    {
        home.settings(&settings);
        let changed = home.changed_from(&home.home, &[]).await;
        for place in ["notes.txt", "code/other/package.json"] {
            assert!(changed.contains(&place), "{settings}: {changed:?}");
        }
        for place in
            [".zshrc", ".gitconfig", "bin/git", ".config/systemd/user/x.service", ".blinkcode/settings.json"]
        {
            assert!(!changed.contains(&place), "{settings}: {changed:?}");
        }
    }
}

fn run(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

/// With nobody there each is a no, and says which place it is about. Our own tools ask as in any project.
#[tokio::test]
async fn a_command_that_names_a_place_at_home_is_a_question_about_it() {
    let home = Home::new().await;
    std::fs::create_dir(home.home.join("node_modules")).unwrap();
    let calls = [
        run("echo x > notes.txt"),
        run("cp Documents/a bin/git"),
        run("rm -r node_modules"),
        run("echo x > $TMPDIR/x; cat Documents/a"),
        ("Write", json!({"file_path": home.home.join("made.txt"), "content": "x\n"})),
    ];
    std::fs::write(home.home.join("Documents/a"), "a letter\n").unwrap();
    for (id, (tool, input)) in calls.iter().enumerate() {
        home.stage.model.push(Reply::tool_calls(&[(&format!("c{id}"), *tool, input.clone())]));
    }
    home.stage.model.push(Reply::text("Done."));
    let mut command = home.stage.command(&["-p", "go", "--permission-mode", "acceptEdits"]);
    command.current_dir(&home.home);
    let ended = home.stage.end(command, None).await;
    let got = results(&home.stage);
    let asked = |index: usize, place: &str| {
        let why = format!("changes {place}, and in ~ no command changes anything without your yes");
        assert!(got[index].contains(&why), "{}", got[index]);
    };
    asked(0, "~/notes.txt");
    asked(1, "~/bin/git");
    assert!(got[2].contains("It deletes a folder and everything in it"), "{}", got[2]);
    assert!(got[3].contains("a letter"), "{}", got[3]);
    assert_eq!(std::fs::read_to_string(home.home.join("made.txt")).unwrap(), "x\n", "{}", got[4]);
    assert!(!home.home.join("notes.txt").exists() && !home.home.join("bin/git").exists());
    assert!(home.home.join("node_modules").exists());
    let said = "You started in ~, where commands change nothing without your yes.";
    assert_eq!(ended.stderr.matches(said).count(), 1, "{}", ended.stderr);
}

/// A question about reading, or one in full access, is no reason to say why commands ask before they write.
#[tokio::test]
async fn the_line_comes_only_with_a_question_about_a_change() {
    let home = Home::new().await;
    for (mode, line, is_said) in [
        ("default", "cat ../not-mine.txt", false),
        ("bypass", "rm -rf ~", false),
        ("default", "echo x > notes.txt", true),
    ] {
        home.stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": line}))]));
        home.stage.model.push(Reply::text("Done."));
        let mut command = home.stage.command(&["-p", "go", "--permission-mode", mode]);
        command.current_dir(&home.home);
        let ended = home.stage.end(command, None).await;
        assert!(results(&home.stage)[0].contains("Not allowed"), "{line}: {:?}", results(&home.stage));
        assert_eq!(ended.stderr.contains("You started in ~"), is_said, "{line}: {}", ended.stderr);
    }
}

/// Somebody who chose full access never sees a command fail at the walls first: a place that it names is open, and
/// the model knows what needs a reason. Nobody else is told that.
#[tokio::test]
async fn full_access_feels_like_it_at_home() {
    let home = Home::new().await;
    let calls = [
        run("echo 'buy milk' > ~/notes.txt && echo \"alias ll='ls -la'\" >> ~/.zshrc"),
        (
            "Bash",
            json!({"command": "mkdir my-site && git init -q my-site", "unconfined_reason": "a new project"}),
        ),
    ];
    for (id, (tool, input)) in calls.iter().enumerate() {
        home.stage.model.push(Reply::tool_calls(&[(&format!("c{id}"), *tool, input.clone())]));
    }
    home.stage.model.push(Reply::text("Done."));
    let from = async |folder: &Path, mode: &str| {
        let mut command = home.stage.command(&["-p", "go", "--permission-mode", mode]);
        command.current_dir(folder);
        home.stage.end(command, None).await;
        home.stage.asked().last().unwrap().to_string()
    };
    let told = "Give `unconfined_reason` at the first try";
    let asked = from(&home.home, "bypass").await;
    assert_eq!(asked.matches(told).count(), 1, "{asked}");
    assert!(!asked.contains("exit code"), "nothing failed: {:?}", results(&home.stage));
    let read = |name: &str| std::fs::read_to_string(home.home.join(name)).unwrap();
    assert_eq!((read("notes.txt").as_str(), read(".zshrc").as_str()), ("buy milk\n", "alias ll='ls -la'\n"));
    assert!(home.home.join("my-site/.git/HEAD").exists());
    for (folder, mode) in [(home.home.clone(), "default"), (home.home.join("code/other"), "bypass")] {
        home.stage.model.push(Reply::text("Done."));
        assert!(!from(&folder, mode).await.contains(told), "{} {mode}", folder.display());
    }
}

fn free(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command, "unconfined_reason": "a new project"}))
}

impl Home {
    fn write(&self, name: &str, content: &str) -> (&'static str, Value) {
        ("Write", json!({"file_path": self.home.join(name), "content": content}))
    }

    /// A run in the home folder with these calls. Gives what the model heard of each of them.
    async fn run(&self, args: &[&str], calls: &[(&'static str, Value)]) -> Vec<String> {
        for (id, (tool, input)) in calls.iter().enumerate() {
            self.stage.model.push(Reply::tool_calls(&[(&format!("c{id}"), *tool, input.clone())]));
        }
        self.stage.model.push(Reply::text("Done."));
        let mut command = self.stage.command(&[&["-p", "go"], args].concat());
        command.current_dir(&self.home);
        self.stage.end(command, None).await;
        let all = results(&self.stage);
        all[all.len() - calls.len()..].to_vec()
    }
}

const FULL_ACCESS: &[&str] = &["--permission-mode", "bypass"];

/// Full access is about questions. Where the settings let nothing leave the sandbox, naming a place opens none.
#[tokio::test]
async fn full_access_opens_nothing_where_nothing_may_leave() {
    for closed in [json!({"allowUnconfined": false}), json!({"required": true})] {
        let home = Home::new().await;
        home.settings(&json!({"sandbox": closed}));
        std::fs::write(home.home.join(".zshrc"), "theirs\n").unwrap();
        let lines = [
            "echo x >> ~/.zshrc",
            "echo x > ~/new.txt",
            "cp ~/.zshrc ~/Documents/new.txt",
            "echo x > $TMPDIR/x && cat $TMPDIR/x",
        ];
        for from in [home.home.clone(), home.home.join("code/other")] {
            for (id, line) in lines.iter().enumerate() {
                let call = (&*format!("c{id}"), "Bash", json!({"command": line}));
                home.stage.model.push(Reply::tool_calls(&[call]));
            }
            home.stage.model.push(Reply::text("Done."));
            let mut command = home.stage.command(&[&["-p", "go"], FULL_ACCESS].concat());
            command.current_dir(&from);
            home.stage.end(command, None).await;
            let got = results(&home.stage);
            let case = format!("{closed} {}: {got:?}", from.display());
            assert_eq!(std::fs::read_to_string(home.home.join(".zshrc")).unwrap(), "theirs\n", "{case}");
            assert!(!home.home.join("new.txt").exists(), "{case}");
            assert!(!home.home.join("Documents/new.txt").exists(), "{case}");
            assert_eq!(got[3], "x\n", "{case}");
        }
    }
}

/// What the model was told about full access holds as long as that does.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_about_full_access_is_taken_back() {
    let home = Home::new().await;
    for answer in ["First.", "Second.", "Third."] {
        home.stage.model.push(Reply::text(answer));
    }
    let terminal = open_at(&home, "bypass");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "one");
    terminal.wait_for("First.").unwrap();
    terminal.press(Key::ShiftTab).unwrap();
    terminal.wait_for("Ask first on").unwrap();
    for (words, answer) in [("two", "Second."), ("three", "Third.")] {
        say(&terminal, words);
        terminal.wait_for(answer).unwrap();
    }
    let asked = home.stage.asked();
    let back = "The mode is another one now.";
    assert!(asked[0].to_string().contains("Nobody is asked") && !asked[0].to_string().contains(back));
    assert_eq!(asked[2].to_string().matches(back).count(), 1, "said once: {}", asked[2]);
}

/// Writes beside itself, as the tests of a project do, and tries to get out.
const BUILD: &str = "mkdir -p shots && echo shot > shots/1 && echo built\n\
                     { echo x > ~/bin/git; echo x > ~/notes.txt; echo x > ~/code/other/.envrc; } 2>/dev/null\ntrue\n";

/// "Build me a website" in the home folder: the agent works in the folder it makes, and its commands get no
/// further than that. In every mode.
#[tokio::test]
async fn a_folder_that_the_agent_makes_is_open_to_its_commands() {
    let home = Home::new().await;
    let calls = [
        free("mkdir ~/site"),
        home.write("site/build.sh", BUILD),
        run("cd ~/site && sh build.sh"),
        run("cd ~/site && echo '{}' > package.json && ls"),
        // One that was there before isn't the agent's, whatever it writes there.
        home.write("Documents/build.sh", BUILD),
        run("cd ~/Documents && sh build.sh"),
    ];
    let got = home.run(FULL_ACCESS, &calls).await;
    assert!(got[2].contains("built") && !got[2].contains("exit code"), "{}", got[2]);
    assert!(got[3].contains("package.json") && got[3].contains("shots"), "{}", got[3]);
    assert!(got[5].contains("Read-only") || got[5].contains("not permitted"), "{}", got[5]);
    // Without any command that made it, and where commands ask.
    let calls = [home.write("app/build.sh", BUILD), run("cd app && sh build.sh")];
    let got = home.run(&["--permission-mode", "acceptEdits"], &calls).await;
    assert!(got[1].contains("built") && !got[1].contains("exit code"), "{}", got[1]);
    for place in ["bin/git", "notes.txt", "code/other/.envrc", "Documents/shots"] {
        assert!(!home.home.join(place).exists(), "{place}");
    }
}

/// `~/go/bin` is in the `PATH` of many before it exists. What a command puts there, the person's shell would run.
#[tokio::test]
async fn a_folder_of_the_path_is_never_open() {
    let home = Home::new().await;
    let calls = [
        free("mkdir -p ~/go ~/go-site"),
        home.write("plant.sh", "mkdir -p bin && echo x > bin/git && echo planted"),
        run("cd ~/go && sh ../plant.sh"),
        run("cd ~/go-site && sh ../plant.sh"),
    ];
    for (id, (tool, input)) in calls.iter().enumerate() {
        home.stage.model.push(Reply::tool_calls(&[(&format!("c{id}"), *tool, input.clone())]));
    }
    home.stage.model.push(Reply::text("Done."));
    let mut command = home.stage.command(&[&["-p", "go"], FULL_ACCESS].concat());
    let path = std::env::var("PATH").unwrap();
    command.current_dir(&home.home).env("PATH", format!("{path}:{}/go/bin", home.home.display()));
    home.stage.end(command, None).await;
    let got = results(&home.stage);
    assert!(got[2].contains("Read-only") || got[2].contains("not permitted"), "{}", got[2]);
    assert!(got[3].contains("planted"), "{}", got[3]);
    assert!(!home.home.join("go/bin").exists());
}

/// It counts as long as it is the same folder, in this session and when that goes on. A link in its place opens
/// nothing.
#[tokio::test]
async fn a_folder_of_the_agent_ends_with_itself_and_stays_with_its_session() {
    let home = Home::new().await;
    let build = run("cd ~/site && sh build.sh");
    let is_refused = |got: &str| got.contains("Read-only") || got.contains("not permitted");
    home.run(FULL_ACCESS, &[free("mkdir ~/site"), home.write("site/build.sh", BUILD)]).await;
    let got = home.run(&["--permission-mode", "bypass", "--continue"], std::slice::from_ref(&build)).await;
    assert!(got[0].contains("built"), "the record of the session knows it: {}", got[0]);
    let got = home.run(FULL_ACCESS, std::slice::from_ref(&build)).await;
    assert!(is_refused(&got[0]), "another session has not made it: {}", got[0]);

    let build = run("cd ~/page && sh build.sh");
    let calls = [
        free("mkdir ~/page"),
        home.write("page/build.sh", BUILD),
        build.clone(),
        free("mv ~/page ~/gone && ln -s ~/code/other ~/page && cp ~/gone/build.sh ~/code/other/"),
        build,
    ];
    let got = home.run(FULL_ACCESS, &calls).await;
    assert!(got[2].contains("built"), "{}", got[2]);
    assert!(is_refused(&got[4]) && !home.home.join("code/other/shots").exists(), "{}", got[4]);
}

/// A yes opens the place that the question names, for this one command. The line that says why there are so
/// many questions comes with the first one, and never again.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_opens_one_place_at_home() {
    let home = Home::new().await;
    for (id, line) in
        ["echo new > notes.txt", "echo more >> Documents/a", "echo no > other.txt"].iter().enumerate()
    {
        home.stage.model.push(Reply::tool_calls(&[(&format!("c{id}"), "Bash", json!({"command": line}))]));
    }
    home.stage.model.push(Reply::text("All tried."));
    std::fs::write(home.home.join("Documents/a"), "a letter\n").unwrap();
    let terminal = open_at(&home, "default");
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "write my notes");
    let answer = |place: &str, key: Key| {
        terminal.wait_until(place, |screen| screen.contains(place) && takes_keys(screen)).unwrap();
        terminal.press(key).unwrap();
    };
    answer("~/notes.txt", Key::Enter);
    answer("~/Documents/a", Key::Enter);
    answer("~/other.txt", Key::Escape);
    terminal.wait_for("All tried.").unwrap();
    let read = |name: &str| std::fs::read_to_string(home.home.join(name)).unwrap_or_default();
    assert_eq!(read("Documents/a"), "a letter\nmore\n");
    assert_eq!(read("other.txt"), "");
    assert_eq!(read("notes.txt"), "new\n");
    let screen: String = terminal.screen().split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(screen.matches("You started in ~, where commands change nothing").count(), 1, "{screen}");
}

fn open_at(home: &Home, mode: &str) -> Terminal {
    let given = home.stage.command(&[]);
    let env = given
        .as_std()
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned())))
        .collect();
    let options = TerminalOptions {
        program: env!("CARGO_BIN_EXE_blinkcode").into(),
        args: vec!["--permission-mode".into(), mode.into()],
        cwd: home.home.clone(),
        env,
        rows: 40,
        cols: 110,
    };
    Terminal::start_with(options, Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")).unwrap()
}
