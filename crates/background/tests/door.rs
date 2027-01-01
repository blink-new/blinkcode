//! Who gets in at the door of a session.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

use std::{ffi::OsString, os::unix::fs::PermissionsExt, path::Path, time::Duration};

use blinkcode_background::{
    detach,
    door::{Door, Knock, enter},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const HANGS: Duration = Duration::from_secs(60);

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn the_door_is_for_one_person_and_one_session() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("run/01mb4v");
    assert!(enter(&path).await.unwrap().is_none(), "there is nobody yet");
    let door = Door::open(&path).await.unwrap();
    assert_eq!((mode(path.parent().unwrap()), mode(&path)), (0o700, 0o600));
    let second = Door::open(&path).await.err().unwrap();
    assert_eq!(second.kind(), std::io::ErrorKind::AddrInUse);
    // That look was a knock too.
    assert!(matches!(door.next().await.unwrap(), Knock::Come(_)));

    let mut outside = enter(&path).await.unwrap().unwrap();
    let Knock::Come(mut visitor) = door.next().await.unwrap() else { panic!("we may come in") };
    assert_eq!(visitor.process, std::process::id());
    assert_eq!(visitor.program, std::env::current_exe().ok(), "the system says who it is");
    outside.write_all(b"hello").await.unwrap();
    let mut said = [0; 5];
    visitor.stream.read_exact(&mut said).await.unwrap();
    assert_eq!(&said, b"hello");

    // One that was killed leaves its socket behind.
    drop(door);
    assert!(!path.exists());
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists() && enter(&path).await.unwrap().is_none());
    drop(Door::open(&path).await.unwrap());
}

/// This test stands in for a session, and what it starts for one of its commands: a script that
/// was allowed to run outside the sandbox may not answer questions.
#[tokio::test]
async fn a_command_of_a_session_does_not_get_in() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("run/a");
    let door = Door::open(&path).await.unwrap();
    let script = "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.recv(1)";
    let mut child = tokio::process::Command::new("sh")
        .args(["-c", "python3 -c \"$0\" \"$1\"; true", script])
        .arg(&path)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let knock = tokio::time::timeout(HANGS, door.next()).await.unwrap().unwrap();
    let Knock::Refused(_, why) = knock else { panic!("it came in: {knock:?}") };
    assert!(
        why.contains(&format!("process {}", std::process::id())) && why.contains("another terminal"),
        "{why}"
    );
    child.kill().await.unwrap();
}

/// A session in a container of its own can't see where somebody from outside comes from. So they
/// don't get in, though it is the same person.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn who_can_not_be_placed_does_not_get_in() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("run/a");
    let session = std::env::current_exe().unwrap();
    let mut space = tokio::process::Command::new("unshare");
    space.args(["--user", "--map-current-user", "--pid", "--fork"]).arg(session);
    space.args(["--ignored", "--exact", "a_session_in_another_space"]).env("DOOR", &path).kill_on_drop(true);
    let mut space = space.spawn().unwrap();
    let knock = async {
        loop {
            if let Some(stream) = enter(&path).await.unwrap() {
                return Some(stream);
            }
            if space.try_wait().unwrap().is_some() {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let Some(mut stream) = tokio::time::timeout(HANGS, knock).await.unwrap() else {
        // Not every system lets a person make such a space.
        return;
    };
    let mut said = String::new();
    tokio::time::timeout(HANGS, stream.read_to_string(&mut said)).await.unwrap().unwrap();
    assert!(said.contains("doesn't say where this program comes from"), "{said}");
}

/// The other half of the test above.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "started by another test, in a space of its own"]
async fn a_session_in_another_space() {
    let Some(path) = std::env::var_os("DOOR") else { return };
    let door = Door::open(Path::new(&path)).await.unwrap();
    let mut said = match door.next().await.unwrap() {
        Knock::Refused(stream, why) => (stream, why),
        Knock::Come(visitor) => (visitor.stream, "come in".into()),
    };
    said.0.write_all(said.1.as_bytes()).await.unwrap();
}

/// It has a session of the system of its own, and reads what it has to know from its input. How
/// it ends is known to whoever started it.
#[test]
fn a_detached_program_has_no_terminal_and_no_secret_in_its_arguments() {
    let script = "read secret; echo \"got $secret\"; ps -o pid=,pgid= -p $$; echo trouble >&2; exit 7";
    let arguments = ["-c", script].map(OsString::from);
    let child = detach::start(Path::new("/bin/sh"), &arguments, b"plum\n").unwrap();
    let process = child.id();
    let ended = child.wait_with_output().unwrap();
    let said = String::from_utf8(ended.stdout).unwrap();
    let (first, ids) = said.split_once('\n').unwrap();
    assert_eq!(
        (first, ended.stderr.as_slice(), ended.status.code()),
        ("got plum", &b"trouble\n"[..], Some(7))
    );
    let ids: Vec<u32> = ids.split_whitespace().map(|id| id.parse().unwrap()).collect();
    assert_eq!(ids, [process, process], "it leads a group of its own, so no Ctrl+C of ours reaches it");
}
