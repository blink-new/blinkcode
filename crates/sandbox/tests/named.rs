//! What the caller of the sandbox names, usually from the settings: places that are open although
//! we hide them, places that stay as they are, and sockets.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{io::Write, os::unix::net::UnixListener, path::Path};

use support::{Ground, quoted, write};

/// Only what is named, and only for reading.
#[tokio::test]
async fn a_place_we_hide_can_be_opened_for_reading() {
    let mut ground = Ground::new();
    let home = ground.home.clone();
    let files = [".aws/config", ".aws/credentials", ".config/gh/hosts.yml", ".ssh/id", ".ssh/known_hosts"];
    for file in files {
        write(&home.join(file), "SECRET");
    }
    ground.writable.push(home.clone());
    let sees = async |ground: &Ground| {
        let mut seen = Vec::new();
        for file in files {
            if ground.inside(&format!("cat ~/{file}")).await.out == "SECRET" {
                seen.push(file);
            }
        }
        seen
    };
    assert!(sees(&ground).await.is_empty());
    for (readable, unreadable, open) in [
        (vec![".aws"], vec![], vec![".aws/config", ".aws/credentials"]),
        (vec![".ssh/known_hosts"], vec![], vec![".ssh/known_hosts"]),
        (vec![".config/gh", ".ssh/id"], vec![], vec![".config/gh/hosts.yml", ".ssh/id"]),
        // A folder around them doesn't name them.
        (vec![".config", "."], vec![], vec![]),
        // What the caller hides beats this for the same path, and the more exact path counts.
        (vec![".aws"], vec![".aws"], vec![]),
        (vec![".aws"], vec![".aws/credentials"], vec![".aws/config"]),
        (vec![".aws/config"], vec![".aws"], vec![".aws/config"]),
    ] {
        ground.readable = readable.iter().map(|place| home.join(place)).collect();
        ground.hidden = unreadable.iter().map(|place| home.join(place)).collect();
        assert_eq!(sees(&ground).await, open, "{readable:?} without {unreadable:?}");
        for file in &open {
            let command = format!("echo new > ~/{file}");
            assert_ne!(ground.inside(&command).await.code, 0, "{file} is open for reading alone");
        }
    }
    ground.hidden = vec![];

    // The most of the home folder can be hidden, and some of it named.
    write(&home.join("notes"), "SECRET");
    write(&home.join(".cargo/env"), "works");
    (ground.writable, ground.hidden) = (vec![ground.project.clone()], vec![home.clone()]);
    ground.readable = vec![home.join(".cargo")];
    ground.only_seen_without("cat ~/notes").await;
    assert_eq!(ground.inside("cat ~/.cargo/env").await.ok(), "works");

    // Named as writable too, it is both.
    ground.hidden = vec![];
    ground.writable = vec![ground.project.clone(), home.join(".aws")];
    ground.readable = vec![home.join(".aws")];
    assert_eq!(ground.inside("echo new > ~/.aws/config && cat ~/.aws/config").await.ok(), "new\n");
    ground.readable = vec![];
    assert_ne!(ground.inside("cat ~/.aws/config").await.code, 0, "writable alone opens nothing hidden");

    // One that isn't hidden stays as it was.
    ground.write("file", "old");
    ground.readable = vec![ground.project.join("file")];
    assert_eq!(ground.inside("echo new > file && cat file").await.ok(), "new\n");
}

/// Also when a place inside it is named among the writable ones, and when it isn't there.
#[tokio::test]
async fn what_is_read_only_beats_what_is_writable() {
    let mut ground = Ground::new();
    let project = ground.project.clone();
    ground.write("vendor/deep/file", "old");
    ground.read_only = vec![project.join("vendor"), project.join("dist")];
    let file = project.join("vendor/deep/file");
    let is_old = || std::fs::read_to_string(&file).is_ok_and(|text| text == "old");
    let reset = || {
        let _ = std::fs::remove_dir_all(project.join("vendor"));
        let _ = std::fs::remove_dir_all(project.join("dist"));
        write(&file, "old");
    };
    let named = [vec![], vec!["vendor"], vec!["vendor/deep"], vec!["vendor/deep/file", "dist/"]];
    for names in named {
        ground.writable = vec![project.clone()];
        ground.writable.extend(names.iter().map(|name| project.join(name)));
        for command in ["echo new > vendor/deep/file", "rm -r vendor", "mv vendor other && mkdir vendor"] {
            ground.only_without(command, || !is_old(), reset).await;
            let _ = std::fs::remove_dir_all(project.join("other"));
        }
        let make = "mkdir dist && echo new > dist/x";
        ground.only_without(make, || project.join("dist/x").exists(), reset).await;
        assert!(!project.join("dist").exists(), "nothing stays behind of what kept it away");
        assert_eq!(ground.inside("cat vendor/deep/file").await.ok(), "old");
        assert_eq!(ground.inside("echo x > fine && cat fine && echo x > $TMPDIR/y").await.ok(), "x\n");
    }

    // The project itself, or a folder around it.
    for place in [project.clone(), ground.root.clone()] {
        ground.read_only = vec![place];
        ground
            .only_without(
                "echo x > new",
                || project.join("new").exists(),
                || {
                    std::fs::remove_file(project.join("new")).unwrap();
                },
            )
            .await;
        ground.inside("echo x > $TMPDIR/y && cat $TMPDIR/y").await.ok();
    }

    // Hidden beats it.
    ground.read_only = vec![project.join("vendor")];
    ground.hidden = vec![project.join("vendor")];
    assert_ne!(ground.inside("cat vendor/deep/file").await.code, 0);
}

/// The part of a repository that belongs to a worktree is open by itself, but not against this.
#[tokio::test]
async fn read_only_holds_for_the_repository_of_a_worktree() {
    let mut ground = Ground::new();
    let start = "git init -q . && git config user.name Ada && git config user.email a@b.c \
                 && git commit -q --allow-empty -m first && git worktree add -q ../tree";
    ground.without(start).await.ok();
    let (repository, tree) = (ground.project.join(".git"), ground.root.join("tree"));
    (ground.project, ground.writable) = (tree.clone(), vec![tree, repository.clone()]);
    let commit = "git commit -q --allow-empty -m more";
    ground.inside(commit).await.ok();
    for place in [repository.clone(), repository.join("worktrees"), repository.join("worktrees/tree")] {
        ground.read_only = vec![place];
        ground.without(commit).await.ok();
        assert_ne!(ground.inside(commit).await.code, 0, "{:?}", ground.read_only);
    }
}

/// A link inside a writable folder can be replaced by something else.
#[tokio::test]
async fn read_only_holds_where_a_link_leads() {
    let mut ground = Ground::new();
    let project = ground.project.clone();
    ground.write("real/file", "old");
    std::os::unix::fs::symlink("real", project.join("link")).unwrap();
    let is_new = || std::fs::read_to_string(project.join("real/file")).unwrap() != "old";
    let reset = || drop(write(&project.join("real/file"), "old"));
    ground.read_only = vec![project.join("link/file")];
    ground.only_without("echo new > real/file", is_new, reset).await;

    // The link itself is out of reach, and what it leads to isn't.
    let outside = ground.outside.join("link");
    std::os::unix::fs::symlink(project.join("real"), &outside).unwrap();
    ground.read_only = vec![outside];
    ground.only_without("echo new > real/file", is_new, reset).await;

    ground.read_only = vec![project.join("link")];
    let command = "rm link && mkdir link";
    if cfg!(target_os = "macos") {
        ground.only_without("echo new > real/file", is_new, reset).await;
        assert_ne!(ground.inside(command).await.code, 0);
    } else {
        let refused = ground.runner_refuses(command).await;
        assert!(refused.contains("is a symbolic link"), "{refused}");
    }
    assert!(project.join("link").is_symlink());
}

/// Between the settings and the command another one can have made a link of them.
#[tokio::test]
async fn nothing_that_is_named_opens_through_a_link() {
    let mut ground = Ground::new();
    let (home, link) = (ground.home.clone(), ground.project.join("link"));
    write(&home.join(".aws/config"), "SECRET");
    let _listener = UnixListener::bind(home.join("socket")).unwrap();
    for (target, is_socket) in [(home.join(".aws/config"), false), (home.join("socket"), true)] {
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let named = if is_socket { &mut ground.unix_sockets } else { &mut ground.readable };
        named.push(link.clone());
        let why = ground.runner_refuses("cat link").await;
        assert!(why.contains("is a symbolic link to"), "{why}");
        (ground.unix_sockets, ground.readable) = (vec![], vec![]);
        std::fs::remove_file(&link).unwrap();
    }
}

/// Whoever may use one can't use the one beside it.
#[tokio::test]
async fn a_socket_that_is_named_can_be_used() {
    let mut ground = Ground::new();
    let ask = |socket: &Path| {
        let connect = "import socket, sys; s = socket.socket(socket.AF_UNIX); s.settimeout(5); \
                       s.connect(sys.argv[1]); print(s.recv(9).decode())";
        format!("python3 -c \"{connect}\" {}", quoted(socket))
    };
    let short = tempfile::Builder::new().prefix("bc").tempdir_in("/tmp").unwrap();
    let hidden = ground.home.join(".gnupg");
    std::fs::create_dir(&hidden).unwrap();
    for folder in [&ground.outside.clone(), &ground.project.clone(), &hidden, short.path()] {
        let [named, other] = ["named", "other"].map(|name| folder.join(name));
        for socket in [&named, &other] {
            let listener = UnixListener::bind(socket).unwrap();
            std::thread::spawn(move || {
                for mut connection in listener.incoming().flatten() {
                    let _ = connection.write_all(b"SECRET");
                }
            });
        }
        ground.unix_sockets = vec![];
        ground.only_seen_without(&ask(&named)).await;
        ground.unix_sockets = vec![named.clone(), folder.join("missing")];
        assert_eq!(ground.inside(&ask(&named)).await.ok(), "SECRET\n", "{}", named.display());
        ground.only_seen_without(&ask(&other)).await;
    }
    // It opens sockets, and no files.
    write(&hidden.join("key"), "SECRET");
    ground.unix_sockets = vec![hidden.join("key"), hidden];
    ground.only_seen_without("cat ~/.gnupg/key").await;
}
