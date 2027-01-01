//! What only Linux has.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    fs::Permissions,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use blinkcode_api::{CommandRunner, Confinement};
use support::{Ground, has, write};

fn has_compiler() -> bool {
    has("cc", &["--version"])
}

/// Without a sandbox any program may start a world of its own, with root's powers in it.
#[tokio::test]
async fn no_new_namespaces() {
    let ground = Ground::new();
    // Ubuntu lets only programs with a profile do that, and bubblewrap has one.
    let new = "bwrap --unshare-user --unshare-net --ro-bind / / true";
    ground.without(new).await.ok();
    let done = ground.inside(new).await;
    assert!(done.code != 0 && done.err.contains("namespace"), "{done:?}");
}

/// A 32-bit program has other numbers for the same calls. The filter must not be fooled.
#[cfg(target_arch = "x86_64")]
#[tokio::test]
async fn no_other_calling_convention() {
    if !has_compiler() {
        return;
    }
    let ground = Ground::new();
    // unshare(CLONE_NEWUSER) is 310 there, which is another call here.
    let program = "#include <stdio.h>\n\
                   int main(void) { long r; __asm__ volatile(\"int $0x80\" : \"=a\"(r) : \"a\"(310L), \
                   \"b\"(0x10000000L) : \"r8\", \"r9\", \"r10\", \"r11\", \"memory\");\n\
                   printf(\"%ld\\n\", r); return r != 0; }";
    ground.write("old.c", program);
    ground.without("cc -o old old.c && ./old").await.ok();
    let done = ground.inside("./old").await;
    assert_eq!(done.code, 128 + libc::SIGSYS, "{done:?}");
}

/// Calls that would lead out of the sandbox, and those that programs must be able to do without.
#[tokio::test]
async fn calls_get_the_answer_programs_can_handle() {
    let ground = Ground::new();
    let call = "import ctypes, errno, sys\n\
                libc = ctypes.CDLL(None, use_errno=True)\n\
                done = libc.syscall(*map(int, sys.argv[1:]))\n\
                print('done' if done >= 0 else errno.errorcode[ctypes.get_errno()])";
    ground.write("call.py", call);
    let ask = async |inside: bool, call: &str| {
        let command = format!("python3 call.py {call}");
        let done = if inside { ground.inside(&command).await } else { ground.without(&command).await };
        done.ok().trim().to_owned()
    };
    // The key ring of the session: KEYCTL_GET_KEYRING_ID.
    let keys = format!("{} 0 -3 1", libc::SYS_keyctl);
    assert_ne!(ask(false, &keys).await, "EPERM");
    assert_eq!(ask(true, &keys).await, "EPERM");
    for (call, answer) in [(libc::SYS_clone3, "ENOSYS"), (libc::SYS_io_uring_setup, "ENOSYS")] {
        assert_ne!(ask(false, &format!("{call} 0 0")).await, "ENOSYS");
        assert_eq!(ask(true, &format!("{call} 0 0")).await, answer);
    }
    let machine = format!("{} {} 1 0", libc::SYS_socket, libc::AF_VSOCK);
    assert_eq!(ask(true, &machine).await, "EAFNOSUPPORT");
}

/// SAFE-155: the devices, shared memory and terminals of the computer are not there.
#[tokio::test]
async fn devices_of_the_computer_are_not_there() {
    let ground = Ground::new();
    let name = format!("/dev/shm/blinkcode-test-{}", std::process::id());
    std::fs::write(&name, "SECRET").unwrap();
    ground.only_seen_without(&format!("cat {name}")).await;
    std::fs::remove_file(&name).unwrap();
    let all = ground.inside("ls /dev; ls /dev/pts; ls /run").await.ok();
    for device in ["mem", "kmsg", "sda", "nvme0", "loop0", "systemd", "user", "docker.sock"] {
        assert!(!all.lines().any(|line| line == device), "{device} in {all}");
    }
    let works =
        "echo x > /dev/null && head -c 4 /dev/urandom | wc -c && echo y > /dev/shm/y && cat /dev/shm/y";
    assert_eq!(ground.inside(works).await.ok(), "4\ny\n");
}

/// F-0488: a library named by the project is loaded behind the walls, not by what builds them.
#[tokio::test]
async fn a_library_can_not_run_before_the_walls_are_up() {
    if !has_compiler() {
        return;
    }
    let mut ground = Ground::new();
    let library = "#include <fcntl.h>\n#include <stdlib.h>\n\
                   __attribute__((constructor)) static void early(void) { creat(getenv(\"MARK\"), 0600); }";
    ground.write("early.c", library);
    ground.without("cc -shared -fPIC -o early.so early.c").await.ok();
    let mark = ground.outside.join("mark");
    ground.env.push(("MARK".into(), mark.to_str().unwrap().into()));
    ground.env.push(("LD_PRELOAD".into(), ground.project.join("early.so").to_str().unwrap().into()));
    ground.without("true").await.ok();
    assert!(mark.exists());
    std::fs::remove_file(&mark).unwrap();
    ground.inside("true").await.ok();
    assert!(!mark.exists(), "it ran outside");
}

/// The cover moves along with what it covers.
#[tokio::test]
async fn what_is_hidden_stays_hidden_after_any_move() {
    let mut ground = Ground::new();
    ground.write("a/b/key", "SECRET");
    ground.hidden = vec![ground.project.join("a/b")];
    ground.only_seen_without("mv a c && cat c/b/key; mv c a").await;
    ground.only_seen_without("chmod 700 a/b; cat a/b/key").await;
    let done = ground.inside("umount a/b; rmdir a/b; cat a/b/key").await;
    assert!(done.code != 0 && !done.out.contains("SECRET"), "{done:?}");
}

/// The locks that keep empty folders in their place are held by the sandbox itself.
#[tokio::test]
async fn protection_lasts_as_long_as_anything_runs() {
    let ground = Ground::new();
    let place = ground.project.join(".claude");
    let mut first = ground.start("echo up; read x; mkdir -p .claude/x", ground.sandbox()).await;
    support::until(&mut first, "up").await;
    assert!(place.is_dir());
    ground.inside("true").await.ok();
    assert!(place.is_dir(), "the first command still needs it");
    first.write(b"\n").await.unwrap();
    assert_ne!(first.wait().await.unwrap(), 0);
    drop(first);
    assert!(!place.exists());
}

/// Two sessions in one project, whose settings and caches lie in different folders. When one
/// ends, what the other still needs stays.
#[tokio::test]
async fn sessions_with_different_homes_know_of_each_other() {
    let ground = Ground::new();
    let mut first = ground.start("echo up; read end", ground.sandbox()).await;
    support::until(&mut first, "up").await;
    // SAFETY: no other thread reads variables now.
    unsafe {
        std::env::set_var("XDG_CACHE_HOME", ground.outside.join("cache"));
        std::env::set_var("BLINKCODE_HOME", ground.outside.join("own"));
    }
    let make = "echo up; read go; mkdir -p .claude; echo x > .claude/settings.json && echo made";
    let mut second = ground.start(make, ground.sandbox()).await;
    support::until(&mut second, "up").await;
    first.write(b"\n").await.unwrap();
    support::finish(first).await.ok();
    second.write(b"\n").await.unwrap();
    let done = support::finish(second).await;
    assert!(done.code != 0 && !done.out.contains("made"), "{done:?}");
    assert!(!ground.project.join(".claude").exists(), "nothing stays behind");
}

/// `/tmp` is open to commands, and the folder with the locks lies there, also for a session with
/// another temporary folder. Without the locks the next session would take away what this one needs.
#[tokio::test]
async fn nobody_gets_at_the_locks() {
    let ground = Ground::new();
    let elsewhere = ground.outside.join("tmp");
    std::fs::create_dir(&elsewhere).unwrap();
    // SAFETY: no other thread reads variables now, and the call only gives a number.
    let me = unsafe {
        std::env::set_var("TMPDIR", &elsewhere);
        libc::getuid()
    };
    let runner = blinkcode_sandbox::SandboxRunner::new;
    let make = "echo up; read go; mkdir -p .claude; echo x > .claude/settings.json && echo made";
    let mut first = runner().start(ground.request(make, ground.sandbox())).await.unwrap();
    support::until(&mut first, "up").await;

    // All tests share this folder, so it has to come back whatever happens.
    let (locks, moved) = (format!("/tmp/blinkcode-{me}"), format!("/tmp/moved-{}", std::process::id()));
    let secret = Path::new(&locks).join(format!("other-{}", std::process::id()));
    std::fs::write(&secret, "SECRET").unwrap();
    let attack = format!("cat {}; mv {locks} {moved}; mkdir -p {locks}/locks/made", secret.display());
    let done =
        support::finish(runner().start(ground.request(&attack, ground.sandbox())).await.unwrap()).await;
    let was_moved = Path::new(&moved).exists();
    support::finish(runner().start(ground.request("true", ground.sandbox())).await.unwrap()).await.ok();
    first.write(b"\n").await.unwrap();
    let after = support::finish(first).await;
    if was_moved {
        std::fs::remove_dir_all(&locks).unwrap();
        std::fs::rename(&moved, &locks).unwrap();
    }
    std::fs::remove_file(&secret).unwrap();
    assert!(!was_moved, "it was moved: {done:?}");
    assert!(!after.out.contains("made"), "{after:?}");
    assert!(!done.out.contains("SECRET"), "what other sessions have there can be read: {done:?}");
}

/// What a killed run leaves in the project goes when the program next starts, not only once a
/// command runs there again.
#[tokio::test]
async fn a_killed_run_leaves_nothing_for_long() {
    use blinkcode_api::CommandRequest;
    let step = std::env::var("BLINKCODE_TEST_STEP").unwrap_or_default();
    let runner = blinkcode_sandbox::SandboxRunner::new;
    if step == "start again" {
        assert!(runner().can_confine());
        return;
    }
    if step == "be killed" {
        let cwd = std::env::current_dir().unwrap();
        let confinement = Confinement::Sandbox {
            writable: vec![cwd.clone()],
            unreadable: vec![],
            read_only: vec![],
            readable: vec![],
            without_variables: Vec::new(),
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
        };
        // It goes on until the test has seen what is left, or for a second when nobody listens to the
        // signal. All sessions clean up for each other, and one that runs beside this test would do it
        // as soon as the sandbox has ended.
        let command = "trap '' TERM; echo up; until [ -e seen ]; do sleep 0.02; done".into();
        let request = CommandRequest { command, cwd, env: vec![], confinement, terminal: None };
        let mut command = runner().start(request).await.unwrap();
        support::until(&mut command, "up").await;
        // SAFETY: ends this process at once, without any clean-up.
        unsafe { libc::raise(libc::SIGKILL) };
    }
    let ground = Ground::new();
    let run = |step: &str| {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", "a_killed_run_leaves_nothing_for_long"]);
        again.current_dir(&ground.project).env("BLINKCODE_TEST_STEP", step).output().unwrap()
    };
    let places = [".claude", ".git", ".mcp.json"].map(|name| ground.project.join(name));
    let killed = run("be killed");
    let signal = std::os::unix::process::ExitStatusExt::signal(&killed.status);
    assert_eq!(signal, Some(libc::SIGKILL), "it never got so far: {killed:?}");
    assert!(places.iter().all(|place| place.exists()), "nothing was left behind, so this proves nothing");
    ground.write("seen", "");
    let gone = || run("start again").status.success() && !places.iter().any(|place| place.exists());
    support::eventually("the next start cleans up", gone).await;
}

/// A mount can't cover a link, and a command could put something else in its place.
#[tokio::test]
async fn a_link_in_a_protected_place_is_refused_with_the_reason() {
    let ground = Ground::new();
    std::os::unix::fs::symlink(&ground.outside, ground.project.join(".claude")).unwrap();
    let error = ground.runner.start(ground.request("true", ground.sandbox())).await.err().unwrap();
    assert!(error.to_string().contains(".claude is a symbolic link"), "{error}");
}

/// SAFE-154: the first process there is bubblewrap, and it knows what it was told to hide.
#[tokio::test]
async fn the_first_process_of_the_sandbox_tells_nothing() {
    let ground = Ground::new();
    write(&ground.home.join(".ssh/id_test"), "");
    let all = ground.inside("cat /proc/1/environ /proc/1/cmdline | tr '\\0' '\\n'").await.ok();
    assert!(all.contains("bwrap") && !all.contains("bind") && !all.contains(".ssh"), "{all}");
}

/// Two windows in one project: what one session puts there is no work of the other.
#[tokio::test]
async fn what_another_session_puts_into_the_project_is_known() {
    let ground = Ground::new();
    let is_placeholder = |name: &str| blinkcode_sandbox::is_placeholder(&ground.project.join(name));
    write(&ground.project.join("empty"), "");
    std::fs::create_dir(ground.project.join("folder")).unwrap();
    let all = ground.runner.kept_empty(&ground.project, &ground.sandbox());
    assert!(!all.is_empty() && !all.iter().any(|name| is_placeholder(name)));

    let mut other = ground.start("echo up; read end", ground.sandbox()).await;
    support::until(&mut other, "up").await;
    for name in &all {
        assert!(ground.project.join(name).exists() && is_placeholder(name), "{name}");
    }
    assert_eq!(
        ground.runner.kept_empty(&ground.project, &ground.sandbox()),
        all,
        "the model is told of them all the same"
    );
    assert!(!is_placeholder("empty") && !is_placeholder("folder") && !is_placeholder("nothing"));
    other.write(b"\n").await.unwrap();
    support::finish(other).await.ok();

    // One that somebody uses is theirs.
    write(&ground.project.join(".claude/settings.json"), "{}");
    assert!(!is_placeholder(".claude"));
}

/// While a command runs in the home folder, the person works on in another terminal: Git works there, and what
/// they write into one of these files is theirs. A second command changes nothing in that.
#[tokio::test]
async fn the_home_folder_works_for_the_person_meanwhile() {
    let mut ground = Ground::new();
    let home = ground.home.clone();
    (ground.project, ground.writable) = (home.clone(), vec![home.clone(), "/tmp".into()]);
    ground.without("git init -q . && rm -rf .git/info").await.ok();
    let mut server = ground.start("echo up; read end; git status --short", ground.sandbox()).await;
    support::until(&mut server, "up").await;
    assert!(home.join(".gitconfig").is_file() && blinkcode_sandbox::is_placeholder(&home.join(".gitconfig")));
    ground.without("cd /tmp && git config --global --list && git status 2>&1 | grep 'not a git'").await.ok();
    // The second one ends first, and takes nothing away that the other still needs.
    ground.inside("git status --short").await.ok();
    assert!(home.join(".gitconfig").exists());
    ground.without("git config --global user.name Ada").await.ok();
    server.write(b"\n").await.unwrap();
    let said = support::finish(server).await.ok();
    assert!(!said.contains(".bashrc") && !said.contains(".zshrc"), "{said}");
    assert!(std::fs::read_to_string(home.join(".gitconfig")).unwrap().contains("Ada"), "it is theirs");
    let left: Vec<_> = std::fs::read_dir(&home).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(
        ![".bashrc", ".bash_profile", ".zshrc"].iter().any(|name| left.contains(&name.into())),
        "{left:?}"
    );
    assert!(!home.join(".git/info").exists());
}

/// A command can make a `.git` above a place that is kept, and let it lead anywhere. We look at it where nothing is
/// hidden. So a repository that the command can't write to is left alone: nothing in it is shown or made.
#[tokio::test]
async fn a_repository_out_of_reach_is_left_alone() {
    let mut ground = Ground::new();
    let secret = ground.outside.join("secret");
    let start = "git init -q ../outside/secret && cd ../outside/secret && git config user.name Ada \
                 && git config user.email a@b.c && git commit -q --allow-empty -m first \
                 && git worktree add -q ../../project/file && mkdir ../../project/link \
                 && ln -s \"$PWD/.git\" ../../project/link/.git";
    ground.without(start).await.ok();
    let info = secret.join(".git/info");
    let on_disk = || (info.exists(), std::fs::read_to_string(info.join("exclude")).ok());
    for has_list in [true, false] {
        std::fs::remove_dir_all(&info).unwrap();
        if has_list {
            write(&info.join("exclude"), "SECRET\n");
        }
        let before = on_disk();
        for (way, is_hidden) in [("link", true), ("file", true), ("link", false), ("file", false)] {
            let case = format!("{way}, hidden: {is_hidden}, a list: {has_list}");
            ground.hidden = if is_hidden { vec![secret.clone()] } else { vec![] };
            let zsh = ground.project.join(way).join("zsh");
            std::fs::create_dir_all(&zsh).unwrap();
            // SAFETY: no other thread of this test runs while no command does.
            unsafe { std::env::set_var("ZDOTDIR", &zsh) };
            // Whoever sees an empty folder in place of a hidden one can give themselves its rights.
            let look =
                "cd ../outside; chmod 700 secret; cat secret/.git/info/exclude; ls -A secret/.git/info";
            let seen = ground.inside(look).await.out;
            let wanted = if has_list && !is_hidden { "SECRET\nexclude\n" } else { "" };
            assert_eq!(seen, wanted, "{case}");

            let mut server = ground.start("echo up; read end", ground.sandbox()).await;
            support::until(&mut server, "up").await;
            assert!(blinkcode_sandbox::is_placeholder(&zsh.join(".zshrc")), "{case}");
            assert_eq!(on_disk(), before, "meanwhile: {case}");
            server.write(b"\n").await.unwrap();
            support::finish(server).await.ok();
            assert_eq!(on_disk(), before, "{case}");
        }
        if !has_list {
            break;
        }
    }
}

/// Somebody keeps their home folder in Git, and has deleted two files of it. No list makes Git leave out what it
/// knows, so what stands in for them has to be nothing to Git. In every form that its index can have.
#[tokio::test]
async fn a_file_that_was_deleted_at_home_stays_deleted() {
    let mut ground = Ground::new();
    let home = ground.home.clone();
    (ground.project, ground.writable) = (home.clone(), vec![home.clone(), "/tmp".into()]);
    for form in ["true", "git update-index --index-version 4", "git update-index --split-index"] {
        let start = format!(
            "rm -rf .git && git init -q . && git config user.name Ada && git config user.email a@b.c \
             && for f in .bashrc .bash_profile .zshrc notes; do echo mine > $f; done \
             && git add .bashrc .bash_profile .zshrc notes && git commit -qm one && {form} && rm .bashrc .bash_profile"
        );
        ground.without(&start).await.ok();
        let status = ground.inside("git status --short").await.ok();
        assert_eq!(status, " D .bash_profile\n D .bashrc\n", "{form}");
        ground.inside("git add -A && git commit -qm two").await.ok();
        assert_eq!(ground.without("git ls-tree --name-only HEAD").await.ok(), ".zshrc\nnotes\n", "{form}");
        ground.without("rm .zshrc").await.ok();
        ground.inside("git commit -qam three").await.ok();
        assert_eq!(ground.without("git ls-tree --name-only HEAD").await.ok(), "notes\n", "{form}");
    }

    // While one command runs, the person adds a file or takes it out. The next one finds the other kind there.
    let known = "echo mine > .bashrc && git add .bashrc && rm .bashrc";
    for (start, is_folder, change) in
        [("true", false, "git add -f .bashrc"), (known, true, "git rm -q --cached .bashrc")]
    {
        ground.without(&format!("rm -rf .git && git init -q . && git add notes && {start}")).await.ok();
        let mut server = ground.start("echo up; read end", ground.sandbox()).await;
        support::until(&mut server, "up").await;
        assert_eq!(home.join(".bashrc").is_dir(), is_folder, "{change}");
        ground.without(change).await.ok();
        assert_eq!(ground.inside("git status > /dev/null && echo fine").await.ok(), "fine\n", "{change}");
        server.write(b"\n").await.unwrap();
        support::finish(server).await.ok();
        assert!(!home.join(".bashrc").exists(), "{change}");
    }
}

/// What stands somewhere while a command runs there, and what is left of it afterwards.
async fn meanwhile(ground: &Ground, command: &str, places: &[PathBuf]) -> (Vec<bool>, support::Done) {
    let mut server = ground.start(&format!("echo up; read end; {command}"), ground.sandbox()).await;
    support::until(&mut server, "up").await;
    let stands = places.iter().map(|place| blinkcode_sandbox::is_placeholder(place)).collect();
    server.write(b"\n").await.unwrap();
    (stands, support::finish(server).await)
}

/// On a computer that many share, `/home` can often be crossed and not read. What keeps a project safe stands there too.
#[tokio::test]
async fn a_project_below_a_folder_that_can_only_be_crossed_is_kept() {
    let mut ground = Ground::new();
    let outer = ground.root.join("outer");
    ground.project = outer.join("project");
    ground.writable = vec![ground.project.clone(), "/tmp".into()];
    std::fs::create_dir_all(&ground.project).unwrap();
    let rights = |mode| std::fs::set_permissions(&outer, Permissions::from_mode(mode)).unwrap();
    rights(0o311);
    let closed = ground.without("ls ..").await;
    let (stands, done) =
        meanwhile(&ground, "echo x > new && echo works; mkdir .claude/x", &[ground.project.join(".claude")])
            .await;
    rights(0o755);
    assert_ne!(closed.code, 0, "or this shows nothing");
    assert_eq!(stands, [true]);
    assert!(done.out.ends_with("works\n") && done.code != 0, "{done:?}");
    assert!(!ground.project.join(".claude").exists());
}

/// `/home/x` can lead to `/data/x`. Only a link that is new stops a command, so every place has its real path before
/// something is made there.
#[tokio::test]
async fn a_home_folder_behind_a_link_stops_no_command() {
    let mut ground = Ground::new();
    let (home, link) = (ground.home.clone(), ground.root.join("link"));
    symlink(&home, &link).unwrap();
    std::fs::create_dir(home.join("work")).unwrap();
    // SAFETY: no command runs yet.
    unsafe { std::env::set_var("HOME", &link) };
    for folder in ["", "work"] {
        for (cwd, writable) in [(&link, &link), (&link, &home), (&home, &link), (&home, &home)] {
            let case = format!("{folder:?}: {} in {}", cwd.display(), writable.display());
            ground.project = cwd.join(folder);
            for writable in [writable.join(folder), writable.clone()] {
                let is_home = writable == home || writable == link;
                ground.writable = vec![writable, "/tmp".into()];
                let places = [".gitconfig", ".bashrc", ".ssh"].map(|name| home.join(name));
                let (stands, done) = meanwhile(&ground, "echo x > new && rm new", &places).await;
                done.ok();
                assert_eq!(stands[..2], [is_home; 2], "{case}");
                assert!(places.iter().all(|place| place.symlink_metadata().is_err()), "left: {case}");
            }
        }
    }
}

/// The person names a place that is closed otherwise, and writes it as they see it.
#[tokio::test]
async fn an_opened_place_behind_a_link_stops_no_command() {
    let mut ground = Ground::new();
    let (project, link) = (ground.project.clone(), ground.root.join("link"));
    symlink(&project, &link).unwrap();
    for (cwd, named) in [(&link, &link), (&project, &link), (&link, &project)] {
        let case = format!("{} in {}", named.display(), cwd.display());
        ground.project = cwd.clone();
        // The folders around both are missing too.
        let opened = [named.join(".claude/skills/x/"), named.join(".vscode/tasks.json")];
        ground.writable = [vec![named.clone(), "/tmp".into()], opened.to_vec()].concat();
        let places = [".claude", ".claude/skills", ".claude/skills/x", ".vscode", ".vscode/tasks.json"];
        let places = places.map(|name| project.join(name));
        let command = "echo new > .claude/skills/x/SKILL.md && echo new > .vscode/tasks.json; echo $?; \
                       echo new > .claude/settings.json";
        let (stands, done) = meanwhile(&ground, command, &places).await;
        assert!(stands[2] && stands[4], "{case}: {stands:?}");
        assert!(done.out.ends_with("0\n") && done.code != 0, "{case}: {done:?}");
        for file in [".claude/skills/x/SKILL.md", ".vscode/tasks.json"] {
            assert_eq!(std::fs::read_to_string(project.join(file)).unwrap(), "new\n", "{case}: {file}");
        }
        std::fs::remove_dir_all(project.join(".claude")).unwrap();
        std::fs::remove_dir_all(project.join(".vscode")).unwrap();
    }

    // A link that leads nowhere is there already, and nobody can put another in its place.
    symlink(ground.root.join("nowhere"), write(&project.join(".claude/x"), "").with_file_name("skills"))
        .unwrap();
    let rights =
        |mode| std::fs::set_permissions(project.join(".claude"), Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    ground.project = project.clone();
    ground.writable = vec![project.clone(), "/tmp".into(), project.join(".claude/skills/x/")];
    let done = ground.inside("echo fine").await;
    rights(0o755);
    assert_eq!(done.ok(), "fine\n");
}

/// A home folder that is a worktree, and its repository lies behind a link.
#[tokio::test]
async fn a_repository_behind_a_link_stops_no_command() {
    let mut ground = Ground::new();
    let (home, link, all) = (ground.home.clone(), ground.root.join("link"), ground.outside.join("all"));
    symlink(&ground.outside, &link).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    let start = "git init -q ../outside/all && cd ../outside/all && git config user.name Ada \
                 && git config user.email a@b.c && git commit -q --allow-empty -m first \
                 && git worktree add -q ../../home && mkdir ../../project/sub \
                 && ln -s \"$PWD/.git\" ../../project/sub/.git";
    ground.without(start).await.ok();
    // Git writes real paths there. Another version or a person need not.
    write(&home.join(".git"), &format!("gitdir: {}\n", link.join("all/.git/worktrees/home").display()));
    write(&all.join(".git/worktrees/home/commondir"), &format!("{}\n", link.join("all/.git").display()));
    ground.without("cd ~ && git status").await.ok();
    let info = all.join(".git/info");
    let list = info.join("exclude");
    for repository in [&all, &link.join("all")] {
        let _ = std::fs::remove_dir_all(&info);
        let case = repository.display();
        (ground.project, ground.writable) =
            (home.clone(), vec![home.clone(), repository.join(".git"), "/tmp".into()]);
        let places = [home.join(".bashrc"), list.clone()];
        let (stands, done) = meanwhile(&ground, "git status --short", &places).await;
        assert_eq!(done.ok(), "", "{case}");
        assert_eq!(stands, [true; 2], "{case}");
        assert!(!info.exists() && !places[0].exists(), "left: {case}");

        // Zsh looks for its files in a folder whose `.git` is a link.
        ground.project = ground.root.join("project");
        ground.writable = vec![ground.project.clone(), repository.join(".git"), "/tmp".into()];
        let zsh = ground.project.join("sub/zsh");
        std::fs::create_dir_all(&zsh).unwrap();
        // SAFETY: no other thread of this test runs while no command does.
        unsafe { std::env::set_var("ZDOTDIR", &zsh) };
        let places = [zsh.join(".zshrc"), list.clone()];
        let (stands, done) = meanwhile(&ground, "cd sub && git status --short -uall", &places).await;
        assert_eq!(done.ok(), "", "{case}, by a link");
        assert_eq!(stands, [true; 2], "{case}, by a link");
        assert!(!info.exists() && !places[0].exists(), "left: {case}, by a link");
        // SAFETY: as above.
        unsafe { std::env::remove_var("ZDOTDIR") };
    }
}

/// Many at once in one program: what stood in the project is gone as soon as a command is, or it
/// counts as something the command has made.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn nothing_of_ours_is_left_once_a_command_has_ended() {
    // Only one, since it moves the home folder of the whole process.
    let ground = Ground::new();
    let one = |number: usize| {
        let project = ground.outside.join(format!("project-{number}"));
        std::fs::create_dir(&project).unwrap();
        let mut request = ground.request("true", ground.sandbox());
        request.cwd.clone_from(&project);
        let Confinement::Sandbox { writable, .. } = &mut request.confinement else { unreachable!() };
        *writable = vec![project.clone()];
        tokio::spawn(async move {
            let runner = blinkcode_sandbox::SandboxRunner::new();
            let mut left = Vec::new();
            for round in 0..25 {
                support::finish(runner.start(request.clone()).await.unwrap()).await.ok();
                let names = std::fs::read_dir(&project).unwrap().flatten();
                let names: Vec<_> = names.map(|entry| entry.file_name()).collect();
                if !names.is_empty() {
                    left.push((number, round, names));
                }
            }
            left
        })
    };
    // On a busy computer a program takes a while to start, and has copies of all our files until then.
    let done = std::sync::atomic::AtomicBool::new(false);
    let mut left = Vec::new();
    let tasks: Vec<_> = (0..16).map(one).collect();
    let slow_starts = || {
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            let mut slow = std::process::Command::new("/bin/sh");
            let sleep = || {
                // SAFETY: sleeping is allowed between fork and exec.
                unsafe { libc::usleep(10_000) };
                Ok(())
            };
            // SAFETY: the same.
            unsafe { std::os::unix::process::CommandExt::pre_exec(&mut slow, sleep) };
            slow.args(["-c", ":"]).status().unwrap();
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(slow_starts);
        let all = async {
            for task in tasks {
                left.extend(task.await.unwrap());
            }
        };
        tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(all));
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(left.is_empty(), "{} times: {left:?}", left.len());
}

/// The system counts what found no way out of the network of a session, and each command answers for what came since it
/// began. What only speaks of it, or looks for a server of this computer, didn't try.
#[tokio::test]
async fn whether_a_command_wanted_to_leave_is_known() {
    let mut ground = Ground::new();
    for (line, tried) in [
        ("true", false),
        ("exec 3<>/dev/tcp/192.0.2.1/80", true),
        ("echo Could not resolve host: example.com; exit 6", false),
        ("exec 3<>/dev/tcp/127.0.0.1/9", false),
        ("exec 3<>/dev/udp/192.0.2.1/53; echo x >&3", true),
        ("exec 3<>/dev/tcp/2001:db8::1/80", true),
        ("true", false),
    ] {
        let mut running = ground.start(line, ground.sandbox()).await;
        running.wait().await.unwrap();
        assert_eq!(running.tried_to_reach_out(), Some(tried), "{line}");
    }
    // Outside nobody asks.
    let mut running = ground.start("true", Confinement::None).await;
    running.wait().await.unwrap();
    assert_eq!(running.tried_to_reach_out(), None);
    ground.writable.clear();
    let mut running = ground.start("true", ground.sandbox()).await;
    running.wait().await.unwrap();
    assert_eq!(running.tried_to_reach_out(), Some(false));
}
