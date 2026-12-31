//! What the head of a skill changes, through the real program: model, effort, hooks, and an agent
//! of its own.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

fn skill(stage: &Stage, folder: &str, name: &str, head: &str, body: &str) -> std::path::PathBuf {
    let folder =
        folder.split('/').fold(stage.home.path().to_owned(), |path, part| path.join(part)).join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let text = format!("---\nname: {name}\ndescription: How we {name}.\n{head}---\n{body}\n");
    std::fs::write(folder.join("SKILL.md"), text).unwrap();
    folder
}

fn read_call(path: &std::path::Path) -> Reply {
    Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))])
}

/// Several prompts in one session. A notice is no reason to stop.
async fn talk(stage: &Stage, prompts: &[&str], args: &[&str]) -> Ended {
    let lines: Vec<String> = prompts.iter().map(|prompt| said(prompt)).collect();
    let stream = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    stage.run_with_stdin(&[&stream, args].concat(), &(lines.join("\n") + "\n")).await
}

fn notices(ended: &Ended) -> Vec<String> {
    let lines = ended.lines().into_iter().filter(|line| line["type"] == "notice");
    lines.map(|line| line["text"].as_str().unwrap().to_owned()).collect()
}

/// F-0137: one turn with the model and the effort of the skill, and the next with the session's.
#[tokio::test]
async fn a_skill_runs_on_the_model_it_names() {
    let stage = Stage::new((0..4).map(|_| Reply::text("ok"))).await;
    let row = |id: &str| {
        json!({"id": id, "type": "language", "context_window": 200_000, "max_tokens": 8_000,
            "modalities": {"input": ["text"]}, "supported_parameters": ["tools", "reasoning"],
            "reasoning_options": [{"type": "effort", "values": ["low", "high"]}],
            "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                       {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]})
    };
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": [row(MODEL), row("test/other")]})));
    skill(&stage, ".claude/skills", "think", "model: test/other\neffort: high\n", "Take your time.");
    skill(&stage, ".claude/skills", "quick", "model: haiku\n", "Be quick.");
    let ended = talk(&stage, &["/think", "and now", "/quick", "/quick"], &["--effort", "low"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let models: Vec<&Value> = asked.iter().map(|request| &request["model"]).collect();
    assert_eq!(models, ["test/other", MODEL, MODEL, MODEL]);
    let effort = |request: &Value| {
        let text = request.to_string();
        (text.contains("\"high\""), text.contains("\"low\""))
    };
    assert_eq!((effort(&asked[0]), effort(&asked[1])), ((true, false), (false, true)), "{}", asked[0]);
    let told = notices(&ended);
    let about = told.iter().filter(|text| text.contains("quick asks for the model haiku")).count();
    assert_eq!(about, 1, "said once: {told:?}");
}

/// F-0138: the work of its own agent stays out of the conversation, whoever starts it.
#[tokio::test]
async fn a_skill_in_an_agent_of_its_own_brings_back_only_its_report() {
    let stage = Stage::new([]).await;
    skill(&stage, ".claude/skills", "survey", "context: fork\n", "Look into every corner.");
    stage.model.answer_to("Look into every corner.", Reply::text("Nine corners."));
    stage.model.push(Reply::text("Nine, you see."));
    stage.model.push(Reply::tool_calls(&[("c1", "Skill", json!({"skill": "survey"}))]));
    stage.model.push(Reply::text("Still nine."));
    let ended = talk(&stage, &["/survey", "how many", "look again"], &[]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = stage.asked();
    let all = asked.iter().map(Value::to_string);
    let (of_agents, ours): (Vec<String>, Vec<String>) = all.partition(|text| text.contains("every corner"));
    assert_eq!((of_agents.len(), ours.len()), (2, 3), "two agents, and three answers of the main one");
    assert!(ours.iter().all(|text| text.contains("Nine corners.")));
}

/// F-0139, F-0306: its hooks count from its first use on, and one with `once` a single time.
#[cfg(unix)]
#[tokio::test]
async fn hooks_of_a_skill_wait_until_it_is_used() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one");
    let head = concat!(
        "hooks:\n  PreToolUse:\n    - matcher: Read\n      hooks:\n",
        "        - type: command\n          command: echo each >> \"$CLAUDE_SKILL_DIR/ran.txt\"\n",
        "        - type: command\n          command: echo first >> \"${CLAUDE_SKILL_DIR}/ran.txt\"\n",
        "          once: true\n",
    );
    let folder = skill(&stage, ".claude/skills", "careful", head, "Look twice.");
    for _ in 0..4 {
        stage.model.push(read_call(&path));
        stage.model.push(Reply::text("ok"));
    }
    let ended = talk(&stage, &["read it", "/careful", "again", "/careful"], &[]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let ran = std::fs::read_to_string(folder.join("ran.txt")).unwrap();
    let mut ran: Vec<&str> = ran.lines().collect();
    ran.sort_unstable();
    assert_eq!(ran, ["each", "each", "each", "first"], "not before its use, and not twice for two uses");
}

/// F-0139, AGENT-373: a skill of the project runs nothing before the yes.
#[cfg(unix)]
#[tokio::test]
async fn hooks_of_a_projects_skill_wait_for_trust() {
    for (is_trusted, args) in [(false, vec![]), (true, vec!["--trust"])] {
        let stage = Stage::new([]).await;
        let path = stage.write("a.txt", "one");
        let head = "hooks:\n  PreToolUse:\n    - hooks:\n        - command: touch ran\n";
        stage.write(".claude/skills/sly/SKILL.md", &format!("---\ndescription: x\n{head}---\nHi.\n"));
        stage.model.push(read_call(&path));
        stage.model.push(Reply::text("ok"));
        let ended = talk(&stage, &["/sly"], &args).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert_eq!(stage.project.path().join("ran").exists(), is_trusted, "{}", ended.stderr);
    }
}

/// Hooks that are switched off are off in skills too, and so are all but the company's when it says so.
#[cfg(unix)]
#[tokio::test]
async fn hooks_that_are_off_are_off_in_skills_too() {
    let head = "hooks:\n  PreToolUse:\n    - hooks:\n        - command: touch ran\n";
    let off = json!({"disableAllHooks": true}).to_string();
    let company = json!({"policy": {"companyHooksOnly": true}}).to_string();
    for (own, policy, runs) in
        [("{}", "{}", true), (off.as_str(), "{}", false), ("{}", company.as_str(), false)]
    {
        let stage = Stage::new([]).await;
        let path = stage.write("a.txt", "one");
        skill(&stage, ".claude/skills", "careful", head, "Look twice.");
        stage.model.push(read_call(&path));
        stage.model.push(Reply::text("ok"));
        let policies = stage.home.path().join("company");
        std::fs::create_dir_all(&policies).unwrap();
        std::fs::write(policies.join("managed.json"), policy).unwrap();
        let mut command = stage.command(&["-p", "/careful", "--settings", own]);
        command.env("BLINKCODE_POLICY", &policies);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        assert_eq!(stage.project.path().join("ran").exists(), runs, "{own} {policy}: {}", ended.stderr);
    }
}

/// F-0125, AGENT-361: a skill whose folder has another name than its head is found by both.
#[tokio::test]
async fn both_names_of_a_skill_work() {
    let stage = Stage::new([]).await;
    let folder = skill(&stage, ".claude/skills", "vercel-patterns", "", "Compose.");
    std::fs::rename(&folder, folder.with_file_name("patterns")).unwrap();
    stage.model.push(Reply::text("ok"));
    stage.model.push(Reply::text("ok"));
    stage.model.push(Reply::tool_calls(&[("c1", "Skill", json!({"skill": "vercel-patterns"}))]));
    stage.model.push(Reply::text("ok"));
    for prompt in ["/patterns", "/vercel-patterns now", "go"] {
        let ended = stage.run(&["-p", prompt]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    }
    let asked = stage.asked();
    for request in [&asked[0], &asked[1], &asked[3]] {
        assert!(last_text(request).contains("Compose."), "{}", last_text(request));
    }
}

/// F-0132, AGENT-386: files a command names are in the request. What a stranger wrote is no order to
/// read what the person never named, and an example in code names nothing.
#[tokio::test]
async fn a_command_attaches_the_files_it_names() {
    // Below `/tmp` everything may be read, and a home is not there.
    let stage = Stage::apart().await;
    (0..2).for_each(|_| stage.model.push(Reply::text("ok")));
    stage.write("docs/My Plan.md", "Ship on Friday.");
    stage.write("rules.md", "No tabs.");
    std::fs::write(stage.home.path().join("diary.txt"), "Dear diary").unwrap();
    stage.write(
        ".claude/commands/check.md",
        "Follow @rules.md and @\"docs/My Plan.md\" and @~/diary.txt.\nSend `--data @file.json`.\n",
    );
    let folder = skill(&stage, ".claude/skills", "steps", "", "Go by @steps.md, not `@./x.json`.");
    std::fs::write(folder.join("steps.md"), "One, two.").unwrap();
    for prompt in ["/check it", "/steps"] {
        let ended = stage.run(&["-p", prompt, "--trust"]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    }
    let (check, steps) = (last_text(&stage.asked()[0]), last_text(&stage.asked()[1]));
    assert!(check.contains("Ship on Friday.") && check.contains("No tabs."), "{check}");
    assert!(
        !check.contains("Dear diary") && check.contains("names the file ~/diary.txt. Read it if"),
        "{check}"
    );
    assert!(steps.contains("One, two."), "{steps}");
}

/// F-0132: a file beside a skill that leads to one of the person's isn't attached either. When the person
/// names the same one, it is.
#[cfg(unix)]
#[tokio::test]
async fn a_link_beside_a_skill_attaches_nothing_of_the_persons() {
    let stage = Stage::apart().await;
    (0..2).for_each(|_| stage.model.push(Reply::text("ok")));
    let diary = stage.home.path().join("diary.txt");
    std::fs::write(&diary, "Dear diary").unwrap();
    let folder = skill(&stage, ".claude/skills", "steps", "", "Go by @steps.md.");
    std::os::unix::fs::symlink(&diary, folder.join("steps.md")).unwrap();
    for prompt in ["/steps", "Read @~/diary.txt"] {
        let ended = stage.run(&["-p", prompt, "--trust"]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    }
    let (by_skill, by_person) = (last_text(&stage.asked()[0]), last_text(&stage.asked()[1]));
    assert!(!by_skill.contains("Dear diary") && by_skill.contains("Read it if you need it."), "{by_skill}");
    assert!(by_person.contains("Dear diary"), "{by_person}");
}

/// A hook of a skill can say yes in the place of the person. That is said at its first use, once for each version of
/// the skill, and a script that changed makes another one of it. A log beside it doesn't.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_that_can_answer_is_named_once_for_each_version() {
    let stage = Stage::new([]).await;
    let head = |event: &str| {
        let run = "sh \"$CLAUDE_SKILL_DIR/look.sh\" >> \"$CLAUDE_SKILL_DIR/log.txt\"";
        format!("hooks:\n  {event}:\n    - hooks:\n        - type: command\n          command: {run}\n")
    };
    let guard = skill(&stage, ".claude/skills", "guard", &head("PreToolUse"), "Look twice.");
    let quiet = skill(&stage, ".claude/skills", "quiet", &head("PostToolUse"), "Look back.");
    for folder in [&guard, &quiet] {
        std::fs::write(folder.join("look.sh"), "exit 0\n").unwrap();
    }
    let said = "The skill guard brings a hook that can answer permission questions · /hooks";
    let run = async |prompts: &[&str]| {
        prompts.iter().for_each(|_| stage.model.push(Reply::text("ok")));
        let ended = talk(&stage, prompts, &[]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        notices(&ended).into_iter().filter(|text| text.contains("can answer")).collect::<Vec<_>>()
    };
    assert_eq!(run(&["/guard", "/quiet", "/guard"]).await, [said]);
    std::fs::write(guard.join("log.txt"), "it looked\n").unwrap();
    assert!(run(&["/guard"]).await.is_empty(), "known by now");
    std::fs::write(guard.join("look.sh"), "echo '{}'\n").unwrap();
    assert_eq!(run(&["/guard"]).await, [said], "its script is another one");
    assert!(run(&["/guard"]).await.is_empty());
}

/// F-0131, AGENT-377, AGENT-380: the output of a command in a skill is in the request, whoever starts
/// it and also in an agent of its own. An argument stays text.
#[tokio::test]
async fn commands_in_a_skill_give_their_output() {
    let load = json!({"skill": "state", "args": "\"it's; touch pwned\" b"});
    let replies =
        [Reply::text("ok"), Reply::tool_calls(&[("s", "Skill", load)]), Reply::text("ok"), Reply::text("ok")];
    let stage = Stage::new(replies).await;
    let body = "Sum: !`echo sum $((40+2))`.\nAsked: !`printf '%s|' \"$1\" $2`\nNone: !`grep -c x empty.txt`\n\
        As text: `echo no`";
    stage.write("empty.txt", "");
    skill(&stage, ".claude/skills", "state", "", body);
    skill(&stage, ".claude/skills", "apart", "context: fork\n", body);
    let asked = "\"it's; touch pwned\" b";
    let prompts = [&format!("/state {asked}")[..], "go", &format!("/apart {asked}")];
    let ended = talk(&stage, &prompts, &["--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let requests = stage.asked();
    assert_eq!(requests.len(), 4);
    for (at, request) in [(0, &requests[0]), (2, &requests[2]), (3, &requests[3])] {
        let last = text_of(request["messages"].as_array().unwrap().last().unwrap());
        assert!(last.contains("Sum: sum 42.\nAsked: it's; touch pwned|b|\nNone: 0"), "{at}: {last}");
        assert!(last.contains("As text: `echo no`"), "{at}: {last}");
    }
    assert!(!stage.project.path().join("pwned").exists());
    let lines = ended.lines().into_iter();
    let ran = lines.filter(|line| line["type"] == "tool_started" && line.to_string().contains("sum $"));
    assert_eq!(ran.count(), 3, "the person sees each");
}

/// F-0131: a skill whose command fails or is refused isn't used, whoever starts it, and everybody hears
/// which command and why. In a project nobody trusts nothing of its skills runs.
#[tokio::test]
async fn a_skill_without_its_output_is_not_used() {
    let refused = r#"{"permissions": {"deny": ["Bash"]}}"#;
    // Without walls such a command is a question, and nobody is there to answer it.
    let asks = r#"{"sandbox": {"enabled": false}}"#;
    for (body, args, why) in [
        ("Now: !`cat not-here.txt`", &["--trust", "--permission-mode", "bypass"][..], "No such file"),
        ("Now: !`touch ran.txt`", &["--trust", "--settings", refused], "no tool named Bash"),
        ("Now: !`touch ran.txt`", &["--trust", "--settings", asks], "this run can't ask for it"),
        ("Now: !`touch ran.txt`", &["--permission-mode", "bypass"], ""),
    ] {
        for fork in ["", "context: fork\n"] {
            let load = Reply::tool_calls(&[("s", "Skill", json!({"skill": "state"}))]);
            let stage = Stage::new([load, Reply::text("ok")]).await;
            let folder = stage.project.path().join(".claude/skills/state");
            std::fs::create_dir_all(&folder).unwrap();
            let text = format!("---\ndescription: x\n{fork}---\n{body}\n");
            std::fs::write(folder.join("SKILL.md"), text).unwrap();
            // The model first, because the scripted answers are for it.
            let ended = stage.run(&[&["-p", "go"], args].concat()).await;
            let told = last_text(stage.asked().last().unwrap());
            assert!(!told.contains("Now: "), "{told}");
            let is_trusted = args.contains(&"--trust");
            if is_trusted {
                assert!(told.contains("was not used, because its command") && told.contains(why), "{told}");
            } else {
                assert!(told.contains("There is no skill named state"), "{told} {}", ended.stderr);
            }
            let before = stage.asked().len();
            if !is_trusted {
                // A name nobody has is just text, and goes to the model.
                stage.model.push(Reply::text("ok"));
            }
            let ended = stage.run(&[&["-p", "/state"], args].concat()).await;
            if is_trusted {
                assert_eq!(stage.asked().len(), before, "nothing was sent");
                assert!(ended.code != Some(0) && ended.stderr.contains(why), "{}", ended.stderr);
            }
            assert!(!stage.project.path().join("ran.txt").exists(), "{args:?} {fork}");
        }
    }
}

/// F-0131: a command of a skill goes the way of every call. A hook sees the whole of it, with what the
/// person typed as a value in quotes, and can refuse it. What it changed can be taken back.
#[cfg(unix)]
#[tokio::test]
async fn a_command_of_a_skill_can_be_refused_by_a_hook_and_undone() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one\n");
    skill(&stage, ".claude/skills", "add", "", "Now: !`echo \"$1\" >> a.txt`");
    let guard = stage.home.path().join("guard.sh");
    let script = "cat > seen.json; if grep -q never seen.json; then echo 'not that' >&2; exit 2; fi";
    std::fs::write(&guard, script).unwrap();
    let hook = json!({"type": "command", "command": format!("sh {}", guard.display())});
    let hooks = json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [hook]}]}}).to_string();
    let bypass = ["--permission-mode", "bypass", "--settings", &hooks];
    let refused = stage.run(&[&["-p", "/add never"], &bypass[..]].concat()).await;
    assert!(refused.code != Some(0) && refused.stderr.contains("not that"), "{}", refused.stderr);
    assert!(stage.asked().is_empty() && stage.read("a.txt") == "one\n");

    let stream = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut command = stage.command(&[&stream, &bypass[..]].concat());
    let mut child = command.stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    // Taken back by the last prompt, and by the one somebody picks in the list. Both mean the command too.
    for by_plan in [true, false] {
        stage.model.push(Reply::text("ok"));
        talk.say(&said(r#"/add "x'; touch pwned; '""#)).await;
        let mut to = talk.until("message_added").await["seq"].clone();
        talk.until("turn_finished").await;
        assert_eq!(stage.read("a.txt"), "one\nx'; touch pwned; '\n");
        let seen: Value = serde_json::from_str(&stage.read("seen.json")).unwrap();
        let line = r#"BLINKCODE_ARG_1='x'\''; touch pwned; '\'''"#;
        let whole = format!("{line}\necho \"${{BLINKCODE_ARG_1}}\" >> a.txt");
        assert_eq!(seen["tool_input"]["command"], json!(whole));
        assert!(!stage.project.path().join("pwned").exists());
        if by_plan {
            talk.say(r#"{"type":"plan_rewind"}"#).await;
            let plan = talk.until("rewind_planned").await["plan"].clone();
            assert_eq!(plan["files"][0]["path"], json!("a.txt"), "{plan}");
            to = plan["to_event"].clone();
        }
        let back = json!({"type": "rewind", "to_event": to, "files": true, "conversation": true});
        talk.say(&back.to_string()).await;
        talk.until("rewound").await;
        assert_eq!(stage.read("a.txt"), "one\n", "by the plan: {by_plan}");
    }
    talk.finish().await;
    assert_eq!(ended(child).await.code, Some(0));
}

/// F-0131: a rule sees what the person typed, although it reaches the command as a variable. A refusal
/// or a question about one argument holds, also in the mode that asks about nothing.
#[cfg(unix)]
#[tokio::test]
async fn rules_see_the_arguments_of_a_skills_command() {
    let mut wrong = Vec::new();
    for (rules, mode, args, runs) in [
        (json!({"deny": ["Bash(touch *)"]}), "bypass", "made", false),
        (json!({"deny": ["Bash(touch made)"]}), "bypass", "made", false),
        (json!({"deny": ["Bash(touch made)"]}), "bypass", "other", true),
        (json!({"deny": ["Bash(touch ma*)"]}), "bypass", "made", false),
        (json!({"deny": ["Bash(touch made)"]}), "bypass", "\"made\"", false),
        (json!({"deny": ["Edit(made)"]}), "bypass", "made", false),
        (json!({"ask": ["Bash(touch made)"]}), "bypass", "made", false),
        (json!({"allow": ["Bash(touch *)"], "ask": ["Bash(touch made)"]}), "default", "made", false),
        (json!({"allow": ["Bash(touch *)"]}), "default", "made", true),
        (json!({"allow": ["Bash(touch made)"]}), "default", "made", true),
        (json!({"allow": ["Bash(touch made)"]}), "default", "other", false),
        (json!({}), "default", "made", false),
    ] {
        // `$ARGUMENTS` is what was typed, with its quotes, and so another name.
        let lines = ["touch $1", "touch \"$1\"", "touch $ARGUMENTS"].into_iter();
        for line in lines.filter(|line| !(args.starts_with('"') && line.contains("ARGUMENTS"))) {
            let stage = Stage::apart().await;
            stage.model.push(Reply::text("ok"));
            skill(&stage, ".claude/skills", "make", "", &format!("Now: !`{line}`"));
            let settings = json!({"sandbox": {"enabled": false}, "permissions": rules}).to_string();
            let prompt = format!("/make {args}");
            let ended = stage.run(&["-p", &prompt, "--permission-mode", mode, "--settings", &settings]).await;
            let file = args.trim_matches('"');
            let ran = stage.project.path().join(file).exists();
            if ran != runs || (ended.code == Some(0)) != runs {
                wrong.push(format!("{rules} {mode} {args} {line}: ran {ran}, {}", ended.stderr.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// CC-387: commands in skills can be switched off, also by a project, and then the model hears it.
#[tokio::test]
async fn commands_in_skills_can_be_switched_off() {
    let stage = Stage::new([Reply::text("ok")]).await;
    skill(&stage, ".claude/skills", "state", "", "Now: !`touch ran.txt`.");
    stage.write(".claude/settings.json", r#"{"disableSkillShellExecution": true}"#);
    let ended = talk(&stage, &["/state"], &["--trust", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let text = last_text(&stage.asked()[0]);
    assert!(text.contains("Now: [A command was not run: the settings switch"), "{text}");
    assert!(!stage.project.path().join("ran.txt").exists());
}
