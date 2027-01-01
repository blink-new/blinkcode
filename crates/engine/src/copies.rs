//! Agents in a copy of the project: what they may touch there, and what stays out of reach. The
//! copy itself is made by [`Home`](blinkcode_swarm::Home).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_api::Confinement;
use blinkcode_protocol::{Access, PermissionMode, RuleScope, ScriptSum};
#[cfg(test)]
use blinkcode_swarm::Claim;
use blinkcode_swarm::{CopyFiles, Place as Copy};
use serde_json::json;

use crate::{
    Does, Lending, Loan, PermissionCheck, Permissions, Verdict, host::AgentHost, meter::Meter, place::Place,
};

impl AgentHost {
    /// A place in a copy of the project, for an agent that is started there. It changes what
    /// `copy.claims` covers without a question, and nothing else.
    pub(crate) fn place_in(&self, copy: Copy, purse: Option<Arc<Meter>>) -> Place {
        Place {
            cwd: copy.cwd.clone(),
            files: Arc::new(CopyFiles::new(copy.clone())),
            permissions: Arc::new(self.rules_in(copy)),
            purse,
        }
    }

    /// The rules of the session for a copy of its project.
    pub(crate) fn rules_in(&self, copy: Copy) -> InCopy {
        let shared = &self.shared;
        let depth = copy.cwd.strip_prefix(&copy.root).map_or(0, |inside| inside.components().count());
        let project = shared.cwd.ancestors().nth(depth).unwrap_or(&shared.cwd).to_owned();
        let ours = shared.hooks.scratch().to_owned();
        InCopy { copy, project, ours, rules: Arc::clone(&shared.parts.permissions) }
    }
}

/// The rules in a copy: what they say about the same file or command in the project. A rule names
/// the files of the project, and must hold wherever they are.
pub(crate) struct InCopy {
    copy: Copy,
    /// The root of the person's own folder.
    project: PathBuf,
    /// Where the whole output of a command goes.
    ours: PathBuf,
    rules: Arc<dyn Permissions>,
}

impl Permissions for InCopy {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        match self.judge(request) {
            Verdict::Ask { reason, .. } if request.mode == PermissionMode::DontAsk => Verdict::Deny {
                reason: format!("This needs approval, and this mode doesn't ask for it. {reason}"),
            },
            verdict => verdict,
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.rules.rule_fits(rule, request)
    }

    fn refuses_questions(&self) -> Option<String> {
        self.rules.refuses_questions()
    }

    /// As they are in the copy, because those are the ones that run.
    fn scripts(&self, request: &PermissionCheck<'_>) -> Result<Vec<ScriptSum>, String> {
        self.rules.scripts(request)
    }

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.rules.may_use(mode)
    }

    fn kept_by_a_rule(&self, said: &str) -> Option<String> {
        self.rules.kept_by_a_rule(said)
    }

    fn has_switched(&self, mode: PermissionMode) {
        self.rules.has_switched(mode);
    }

    /// What a skill takes away is taken away in a copy too.
    fn lend(&self, agent_id: Option<&str>, wish: &Lending<'_>) -> Option<Loan> {
        self.rules.lend(agent_id, wish)
    }

    fn does(&self, command: &str, cwd: &Path) -> Does {
        self.rules.does(command, cwd)
    }

    fn exported(&self, variables: &[(String, String)]) {
        self.rules.exported(variables);
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        self.rules.remember(rule, scope)
    }

    /// The copy is its own from the start, whatever is made there.
    fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    fn advice(&self, mode: PermissionMode) -> Option<String> {
        self.rules.advice(mode)
    }
}

impl InCopy {
    fn judge(&self, request: &PermissionCheck<'_>) -> Verdict {
        match request.access {
            Access::Write { paths } => {
                if let Some(reason) = paths.iter().find_map(|path| self.copy.refuses(path)) {
                    return Verdict::Deny { reason };
                }
                // The person said yes to these edits with the plan. What is asked beyond that comes
                // from a rule, or the file is one that decides what may run.
                let mode = match request.mode {
                    PermissionMode::Default | PermissionMode::Auto | PermissionMode::DontAsk => {
                        PermissionMode::AcceptEdits
                    }
                    PermissionMode::AcceptEdits | PermissionMode::Plan | PermissionMode::Bypass => {
                        request.mode
                    }
                };
                let access = Access::Write { paths: self.all_in_project(paths) };
                match self.as_in_project(request, &access, mode) {
                    Verdict::Allow { .. } => Verdict::Allow {
                        by: "its own copy of the project".into(),
                        confinement: self.of_a_command(request),
                    },
                    other => other,
                }
            }
            Access::Read { paths } => {
                let access = Access::Read { paths: self.all_in_project(paths) };
                self.as_in_project(request, &access, request.mode)
            }
            Access::Execute { command, cwd, unconfined_reason, hosts } => {
                let access = Access::Execute {
                    command: self.command_in_project(command),
                    cwd: self.in_project(cwd).swap_remove(0),
                    unconfined_reason: unconfined_reason.clone(),
                    hosts: hosts.clone(),
                };
                let verdict = self.as_in_project(request, &access, request.mode);
                match &verdict {
                    // No walls hold it to the copy, so the rules have to see where it really runs, too.
                    Verdict::Allow { confinement: Confinement::None, .. }
                    | Verdict::Ask { confinement: Confinement::None, .. } => {
                        stricter(verdict, self.rules.check(request))
                    }
                    _ => verdict,
                }
            }
            _ => self.held(self.rules.check(request)),
        }
    }

    fn as_in_project(&self, request: &PermissionCheck<'_>, access: &Access, mode: PermissionMode) -> Verdict {
        let cwd = self.in_project(request.cwd).swap_remove(0);
        self.held(self.rules.check(&PermissionCheck { access, mode, cwd: &cwd, ..*request }))
    }

    /// What a command is held to here. It comes with an edit for what runs by itself after one, such
    /// as a formatter: the worker may have changed what that program reads, so it is held to the
    /// copy like any command of the worker.
    fn of_a_command(&self, request: &PermissionCheck<'_>) -> Confinement {
        let command = "true".to_owned();
        let access = Access::Execute {
            command,
            cwd: self.project.clone(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let input = json!({"command": "true"});
        let check = PermissionCheck { tool: "Bash", input: &input, access: &access, ..*request };
        match self.as_in_project(&check, &access, request.mode) {
            Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement,
            Verdict::Deny { .. } => Confinement::Sandbox {
                writable: Vec::new(),
                read_only: Vec::new(),
                unreadable: Vec::new(),
                readable: Vec::new(),
                without_variables: Vec::new(),
                unix_sockets: Vec::new(),
                network: false,
                only_hosts: None,
                alone: false,
                local_ports: vec![],
            },
        }
    }

    /// The names a file of the copy has in the project: where it really is comes first, then what
    /// it was called, as a rule may name either. What lies outside the copy keeps its own.
    fn in_project(&self, path: &Path) -> Vec<PathBuf> {
        let full = self.copy.cwd.join(path);
        let Some(real) = self.copy.inside(&full) else { return vec![full] };
        let named = full.strip_prefix(&self.copy.root).ok().filter(|named| *named != real);
        [Some(&*real), named].into_iter().flatten().map(|inside| self.project.join(inside)).collect()
    }

    fn all_in_project(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        paths.iter().flat_map(|path| self.in_project(path)).collect()
    }

    fn command_in_project(&self, command: &str) -> String {
        match (self.copy.root.to_str(), self.project.to_str()) {
            (Some(copy), Some(project)) => command.replace(copy, project),
            _ => command.to_owned(),
        }
    }

    fn held(&self, verdict: Verdict) -> Verdict {
        let held = |confinement| held_to_copy(confinement, &self.copy, &self.project, &self.ours);
        match verdict {
            Verdict::Allow { by, confinement } => Verdict::Allow { by, confinement: held(confinement) },
            Verdict::Ask {
                reason,
                suggested_rule,
                destructive,
                leaves_sandbox,
                answered_by,
                by_mode,
                facts,
                confinement,
            } => Verdict::Ask {
                reason,
                suggested_rule,
                destructive,
                leaves_sandbox,
                answered_by,
                by_mode,
                facts,
                confinement: held(confinement),
            },
            deny @ Verdict::Deny { .. } => deny,
        }
    }
}

/// A no wins over a question, and a question over a yes. Of two questions the first is asked, unless only the mode
/// asks there, and whoever answers it must be enough for both.
fn stricter(mut one: Verdict, other: Verdict) -> Verdict {
    match (&mut one, &other) {
        (
            Verdict::Ask {
                reason, suggested_rule, answered_by, destructive, leaves_sandbox, by_mode, ..
            },
            Verdict::Ask {
                reason: words,
                suggested_rule: rule,
                answered_by: there,
                destructive: destroys,
                leaves_sandbox: leaves,
                by_mode: too,
                ..
            },
        ) => {
            if *by_mode && !too {
                (*reason, *suggested_rule) = (words.clone(), rule.clone());
            }
            *answered_by = (*answered_by).max(*there);
            *destructive |= destroys;
            *leaves_sandbox |= leaves;
            *by_mode &= too;
            one
        }
        (Verdict::Deny { .. }, _) | (Verdict::Ask { .. }, Verdict::Allow { .. }) => one,
        (_, Verdict::Deny { .. } | Verdict::Ask { .. }) => other,
        (Verdict::Allow { .. }, Verdict::Allow { .. }) => one,
    }
}

/// What a command in a copy may write: the copy, in place of the project, and what every command
/// needs for itself. No folder of the person is among it, not even one they opened for the session.
/// Where it could write nothing of the project, as in plan mode, it can't write in the copy either.
/// What it may not read or change in the project stays closed in the copy. And it reaches no program
/// outside, through a socket or a port: that one has no walls, and could change the person's folder for it.
fn held_to_copy(confinement: Confinement, copy: &Copy, project: &Path, ours: &Path) -> Confinement {
    match confinement {
        Confinement::None => Confinement::None,
        Confinement::Sandbox {
            writable,
            mut read_only,
            mut unreadable,
            readable,
            without_variables,
            unix_sockets: _,
            network,
            only_hosts,
            alone,
            local_ports: _,
        } => {
            // Every path begins with an empty one.
            let has_ours = !ours.as_os_str().is_empty();
            let (kept, theirs): (Vec<_>, Vec<_>) =
                writable.into_iter().partition(|path| has_ours && path.starts_with(ours));
            let root = (!theirs.is_empty()).then(|| copy.root.clone());
            let twins = |paths: &[PathBuf]| -> Vec<PathBuf> {
                let inside = paths.iter().filter_map(|path| path.strip_prefix(project).ok());
                inside.map(|inside| copy.root.join(inside)).collect()
            };
            let hidden = twins(&unreadable).into_iter().filter(|path| path.symlink_metadata().is_ok());
            unreadable.extend(hidden);
            // Also what isn't there: it can't be made either.
            read_only.extend(twins(&read_only));
            let writable = root.into_iter().chain(kept).collect();
            Confinement::Sandbox {
                writable,
                read_only,
                unreadable,
                readable,
                without_variables,
                unix_sockets: Vec::new(),
                network,
                // It takes hosts away for this one command, here as in the project.
                only_hosts,
                alone,
                local_ports: Vec::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use blinkcode_protocol::AnsweredBy;

    use super::*;

    fn sandbox(writable: &[&str]) -> Confinement {
        walls(writable.iter().map(PathBuf::from).collect(), vec![], vec!["/keys".into()])
    }

    fn walls(writable: Vec<PathBuf>, read_only: Vec<PathBuf>, unreadable: Vec<PathBuf>) -> Confinement {
        let (readable, unix_sockets) = (vec!["/keys/open".into()], vec![]);
        Confinement::Sandbox {
            writable,
            read_only,
            unreadable,
            readable,
            without_variables: vec![],
            unix_sockets,
            network: false,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        }
    }

    #[test]
    fn a_command_in_a_copy_writes_in_no_folder_of_the_person() {
        let copy = Copy { root: "/copy".into(), cwd: "/copy".into(), claims: vec![] };
        let held = |writable: &[&str], ours: &str| {
            held_to_copy(sandbox(writable), &copy, Path::new("/project"), Path::new(ours))
        };
        let usual = ["/project", "/added", "/tmp", "/repo/.git", "/data/out/commands"];
        assert_eq!(held(&usual, "/data/out"), sandbox(&["/copy", "/data/out/commands"]));
        assert_eq!(held(&usual, ""), sandbox(&["/copy"]), "nothing is ours when nobody says what is");
        assert_eq!(held(&["/data/out/commands"], "/data/out"), sandbox(&["/data/out/commands"]), "plan mode");
        let free = held_to_copy(Confinement::None, &copy, Path::new("/project"), Path::new("/x"));
        assert_eq!(free, Confinement::None);
    }

    /// A command without walls is asked about twice, for the project and for where it really runs. A judge
    /// or a hook that may answer one of the questions doesn't answer the other with it.
    #[test]
    fn of_two_questions_the_harder_one_says_who_answers() {
        let asks = |answered_by, destructive, by_mode| Verdict::Ask {
            reason: format!("{answered_by:?}"),
            suggested_rule: None,
            destructive,
            leaves_sandbox: destructive,
            answered_by,
            by_mode,
            facts: json!({"for": "a judge"}),
            confinement: Confinement::None,
        };
        let ask = |answered_by, destructive| asks(answered_by, destructive, false);
        let (easy, hard) = (AnsweredBy::Judge, AnsweredBy::Person);
        for (one, other) in [((easy, false), (hard, true)), ((hard, true), (easy, false))] {
            let both = stricter(ask(one.0, one.1), ask(other.0, other.1));
            let Verdict::Ask { reason, answered_by, destructive, leaves_sandbox, .. } = both else {
                panic!()
            };
            assert_eq!((answered_by, destructive, reason), (hard, true, format!("{:?}", one.0)));
            assert!(leaves_sandbox, "one of them runs outside");
        }
        // That the mode asks is no news, so what else asks is told, in whatever order they come.
        for (one, other) in
            [((easy, true), (hard, false)), ((hard, false), (easy, true)), ((hard, true), (easy, false))]
        {
            let both = stricter(asks(one.0, false, one.1), asks(other.0, false, other.1));
            let Verdict::Ask { reason, answered_by, by_mode, .. } = both else { panic!() };
            let told = if one.1 { other.0 } else { one.0 };
            assert_eq!((reason, answered_by, by_mode), (format!("{told:?}"), hard, false));
        }
        let no = || Verdict::Deny { reason: "no".into() };
        assert!(matches!(stricter(ask(hard, false), no()), Verdict::Deny { .. }));
        assert!(matches!(stricter(no(), ask(easy, false)), Verdict::Deny { .. }));
        let yes = || Verdict::Allow { by: "a rule".into(), confinement: Confinement::None };
        assert!(matches!(stricter(yes(), ask(easy, false)), Verdict::Ask { .. }));
        assert!(matches!(stricter(ask(easy, false), yes()), Verdict::Ask { .. }));
    }

    /// A place that is closed for changes is closed in the copy too, whether it is there or not. And
    /// nobody outside is asked to do what a worker may not.
    #[test]
    fn a_command_in_a_copy_goes_around_no_closed_place() {
        let copy = Copy { root: "/copy".into(), cwd: "/copy".into(), claims: vec![] };
        let mut open = walls(vec!["/project".into()], vec!["/project/ci".into(), "/etc/x".into()], vec![]);
        if let Confinement::Sandbox { unix_sockets, .. } = &mut open {
            unix_sockets.push("/run/docker.sock".into());
        }
        let held = held_to_copy(open, &copy, Path::new("/project"), Path::new(""));
        let read_only = ["/project/ci", "/etc/x", "/copy/ci"].map(PathBuf::from).to_vec();
        assert_eq!(held, walls(vec!["/copy".into()], read_only, vec![]));
    }

    /// A command with a key reaches only the hosts the key is for, also when a worker runs it.
    #[test]
    fn a_command_in_a_copy_reaches_no_more_hosts_than_it_may() {
        let copy = Copy { root: "/copy".into(), cwd: "/copy".into(), claims: vec![] };
        for only in [None, Some(vec![]), Some(vec!["api.example.com".to_owned()])] {
            let mut open = walls(vec!["/project".into()], vec![], vec![]);
            let Confinement::Sandbox { network, only_hosts, .. } = &mut open else { panic!() };
            (*network, *only_hosts) = (true, only.clone());
            let held = held_to_copy(open, &copy, Path::new("/project"), Path::new(""));
            let Confinement::Sandbox { network: true, only_hosts, .. } = held else { panic!() };
            assert_eq!(only_hosts, only);
        }
    }

    /// Rules as the program has them: they know the project by its folder, and nothing of copies.
    struct Theirs {
        project: PathBuf,
        confined: bool,
    }

    impl Permissions for Theirs {
        fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
            let secrets = self.project.join("secrets");
            let confinement =
                walls(vec![self.project.clone()], vec![], vec!["/keys".into(), secrets.clone()]);
            let deny = || Verdict::Deny { reason: "A rule forbids it.".into() };
            let ask = |confinement| Verdict::Ask {
                reason: "It is not allowed yet.".into(),
                suggested_rule: None,
                destructive: false,
                leaves_sandbox: false,
                answered_by: AnsweredBy::Hook,
                by_mode: false,
                facts: serde_json::Value::Null,
                confinement,
            };
            match request.access {
                Access::Read { paths } | Access::Write { paths } => {
                    let writes = matches!(request.access, Access::Write { .. });
                    let holds =
                        |part: &str| paths.iter().any(|path| path.starts_with(self.project.join(part)));
                    if holds("secrets") || writes && holds("migrations") {
                        return deny();
                    }
                    let outside = paths.iter().any(|path| !path.starts_with(&self.project));
                    let is_asked = writes && (request.mode != PermissionMode::AcceptEdits || holds("ci"));
                    if outside || is_asked { ask(confinement) } else { allowed(confinement) }
                }
                Access::Execute { command, cwd, .. } => {
                    if command.split(' ').any(|word| cwd.join(word).starts_with(&secrets)) {
                        return deny();
                    }
                    let confinement = if self.confined { confinement } else { Confinement::None };
                    if cwd.starts_with(&self.project) { allowed(confinement) } else { ask(confinement) }
                }
                _ => allowed(confinement),
            }
        }
        fn may_use(&self, _: PermissionMode) -> Result<(), String> {
            Ok(())
        }

        fn lend(&self, agent_id: Option<&str>, wish: &Lending<'_>) -> Option<Loan> {
            Some(Loan::new((), vec![format!("{agent_id:?} without {}", wish.deny.join(", "))]))
        }
        fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
            None
        }

        fn advice(&self, _: PermissionMode) -> Option<String> {
            None
        }

        fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
            Ok(())
        }
    }

    fn allowed(confinement: Confinement) -> Verdict {
        Verdict::Allow { by: "test".into(), confinement }
    }

    struct Folders {
        _all: tempfile::TempDir,
        project: PathBuf,
        root: PathBuf,
    }

    fn folders() -> Folders {
        let all = tempfile::tempdir().unwrap();
        let place = fs::canonicalize(all.path()).unwrap();
        let (project, root) = (place.join("project"), place.join("copies/t1"));
        for name in ["app", "secrets", "migrations", "ci"] {
            fs::create_dir_all(project.join(name)).unwrap();
            fs::create_dir_all(root.join(name)).unwrap();
        }
        fs::write(root.join("secrets/key"), "k").unwrap();
        Folders { _all: all, project, root }
    }

    impl Folders {
        fn rules(&self, confined: bool) -> InCopy {
            let claims =
                ["app/**", "migrations/**", "ci/**"].map(|claim| Claim::parse(claim).unwrap()).into();
            InCopy {
                copy: Copy { root: self.root.clone(), cwd: self.root.join("app"), claims },
                project: self.project.clone(),
                ours: "/ours".into(),
                rules: Arc::new(Theirs { project: self.project.clone(), confined }),
            }
        }

        fn say(&self, access: Access) -> Verdict {
            self.say_in(PermissionMode::Default, true, access)
        }

        fn say_in(&self, mode: PermissionMode, confined: bool, access: Access) -> Verdict {
            let (input, cwd) = (json!({}), self.root.join("app"));
            let check = PermissionCheck {
                tool: "T",
                input: &input,
                access: &access,
                mode,
                cwd: &cwd,
                secrets: &[],
                agent_id: None,
            };
            self.rules(confined).check(&check)
        }
    }

    fn is_no(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Deny { .. })
    }

    /// A rule that keeps a file closed keeps it closed in every copy, by whatever name it is
    /// reached there, for a tool as for a command.
    #[test]
    fn a_rule_about_a_file_of_the_project_holds_in_a_copy() {
        let folders = folders();
        let root = &folders.root;
        let read = |path: &Path| folders.say(Access::Read { paths: vec![path.to_owned()] });
        let run = |command: &str| {
            let (command, cwd) = (command.to_owned(), root.clone());
            folders.say(Access::Execute { command, cwd, unconfined_reason: None, hosts: Vec::new() })
        };
        assert!(is_no(&read(&root.join("secrets/key"))));
        assert!(is_no(&folders.say(Access::Write { paths: vec![root.join("migrations/1.sql")] })));
        assert!(is_no(&run("cat secrets/key")));
        assert!(is_no(&run(&format!("cat {}", root.join("secrets").join("key").display()))));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("../secrets", root.join("app/harmless")).unwrap();
            assert!(is_no(&read(&root.join("app/harmless/key"))));
        }
        // What walks through a folder, and what no rule can read in a command, stop at the same place.
        for verdict in [read(root), run("sh find-keys")] {
            let Verdict::Allow { confinement, .. } = verdict else { panic!("{verdict:?}") };
            let unreadable = vec!["/keys".into(), folders.project.join("secrets"), root.join("secrets")];
            let writable = vec![root.clone()];
            assert_eq!(confinement, walls(writable, vec![], unreadable));
        }
    }

    /// A limit of a skill reaches the rules of the session, for the agent it is meant for.
    #[test]
    fn a_skill_takes_away_in_a_copy_too() {
        let deny = ["Bash".to_owned()];
        let wish =
            Lending { skill: "s", from: crate::Author::Project, allow: &[], deny: &deny, approved: None };
        let loan = folders().rules(true).lend(Some("a1"), &wish).expect("a loan");
        assert_eq!(loan.problems, ["Some(\"a1\") without Bash"]);
    }

    /// Workers look for files that may not be there, and nobody is asked about that.
    #[test]
    fn a_copy_is_as_open_as_the_project() {
        let folders = folders();
        let root = &folders.root;
        let read = |path: PathBuf| folders.say(Access::Read { paths: vec![path] });
        assert!(matches!(read(root.join("app/not/there.rs")), Verdict::Allow { .. }));
        assert!(matches!(read(root.parent().unwrap().join("t2/a.rs")), Verdict::Ask { .. }));
        let write =
            |mode, name: &str| folders.say_in(mode, true, Access::Write { paths: vec![root.join(name)] });
        for mode in [PermissionMode::Default, PermissionMode::Auto, PermissionMode::DontAsk] {
            assert!(matches!(write(mode, "app/new.rs"), Verdict::Allow { .. }), "{mode:?}");
        }
        for mode in [PermissionMode::Default, PermissionMode::Auto, PermissionMode::AcceptEdits] {
            assert!(matches!(write(mode, "ci/run.yml"), Verdict::Ask { .. }), "a rule asks about it");
        }
        assert!(is_no(&write(PermissionMode::DontAsk, "ci/run.yml")), "nobody is asked, so it is a no");
        assert!(matches!(write(PermissionMode::Plan, "app/new.rs"), Verdict::Ask { .. }));
        assert!(is_no(&write(PermissionMode::Default, "other/new.rs")));
    }

    /// A formatter runs after an edit, and a worker can change its settings in its copy. So what it
    /// may write goes with the edit, and is the copy alone.
    #[test]
    fn what_runs_after_an_edit_is_held_to_the_copy() {
        let folders = folders();
        let edit = || Access::Write { paths: vec![folders.root.join("app/new.rs")] };
        let Verdict::Allow { confinement, .. } = folders.say(edit()) else { panic!("it is its own file") };
        let Confinement::Sandbox { writable, unreadable, .. } = confinement else { panic!("no walls") };
        assert!(matches!(&writable[..], [only] if *only == folders.root), "{writable:?}");
        assert!(unreadable.contains(&folders.root.join("secrets")));
        let free = folders.say_in(PermissionMode::Default, false, edit());
        assert!(matches!(free, Verdict::Allow { confinement: Confinement::None, .. }), "{free:?}");
    }

    /// Without walls the rules are all there is, so they see the real folder as well.
    #[test]
    fn a_command_without_walls_is_judged_where_it_runs() {
        let folders = folders();
        let run = |confined| {
            let (command, cwd) = ("make".to_owned(), folders.root.clone());
            let access = Access::Execute { command, cwd, unconfined_reason: None, hosts: Vec::new() };
            folders.say_in(PermissionMode::Default, confined, access)
        };
        assert!(matches!(run(true), Verdict::Allow { .. }));
        assert!(matches!(run(false), Verdict::Ask { .. }));
    }
}
