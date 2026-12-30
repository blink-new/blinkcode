//! Notes, as files a person can read and change.

mod common;

use std::fs;

use blinkcode_config::{Author, Config, MemoryError, MemoryScope};
use common::World;

/// CC-726, AGENT-343: a note is a plain file outside the repository, with a line in the list.
#[test]
fn a_note_is_a_file_and_a_line() {
    let world = World::new();
    let config = world.load();
    let memory = config.memory(MemoryScope::Project);
    let (note, old) = memory.save("Tests run with pnpm", "Use `pnpm test`, not npm.", Author::Model).unwrap();
    assert!(old.is_none() && !memory.folder().starts_with(world.at("project")));
    let list = fs::read_to_string(memory.index_file()).unwrap();
    assert!(list.starts_with("# Notes\n- [Tests run with pnpm](tests-run-with-pnpm-"), "{list}");
    assert!(list.contains(", by the model)"));
    assert_eq!(memory.notes(), (vec![note], vec![]));
    let prompt = config.memory_prompt();
    assert!(prompt.contains("Tests run with pnpm") && !prompt.contains("not npm"), "{prompt}");
    assert!(config.memory(MemoryScope::User).notes().0.is_empty());
}

/// AGENT-329, AGENT-330, CC-727: the newest are always there, and the size has a limit.
#[test]
fn the_newest_notes_are_listed_first() {
    let world = World::new();
    let memory = world.load().memory(MemoryScope::Project);
    for index in 0..210 {
        memory.save(&format!("fact {index}"), "x", Author::Person).unwrap();
    }
    let index = memory.index();
    assert!(index.text.starts_with("- [fact 209]"), "{}", &index.text[..60]);
    assert_eq!(index.left_out, 10);
    assert!(index.text.contains("(10 older notes are not listed here."));
    assert_eq!(memory.notes().0.len(), 210);
}

/// AGENT-331: no key is ever written.
#[test]
fn a_secret_is_not_saved() {
    let world = World::new();
    let memory = world.load().memory(MemoryScope::User);
    for (summary, text) in [("the key is sk-live-51Habcdefgh1234", ""), ("db", "password: hunter2hunter2")] {
        assert!(matches!(memory.save(summary, text, Author::Person), Err(MemoryError::Secret)));
    }
    assert!(!memory.folder().exists());
}

/// AGENT-333, AGENT-345, AGENT-340: a correction replaces, and every change can be undone.
#[test]
fn a_note_is_corrected_undone_and_forgotten() {
    let world = World::new();
    let config = world.load();
    let memory = config.memory(MemoryScope::Project);
    memory.save("How to build", "make old", Author::Person).unwrap();
    let (new, old) = memory.save("how to BUILD", "make new", Author::Model).unwrap();
    let old = old.unwrap();
    assert_eq!((old.text.as_str(), memory.notes().0.len()), ("make old", 1));
    memory.restore(&old).unwrap();
    assert_eq!(memory.notes().0[0].text, "make old");
    let gone = memory.forget(&new.name).unwrap().unwrap();
    assert_eq!(gone.text, "make old");
    assert_eq!((memory.notes().0.len(), config.memory_prompt().as_str()), (0, ""));
    for name in ["../../evil", "a/b", "MEMORY", ".project", ""] {
        assert!(memory.forget(name).is_err(), "{name}");
    }
}

/// AGENT-335: ten programs add a hundred notes each.
#[test]
fn many_programs_save_at_once() {
    // Windows takes long to put a file safely on the disk.
    let each = if cfg!(windows) { 20 } else { 100 };
    let world = World::new();
    std::thread::scope(|scope| {
        for writer in 0..10 {
            let memory = world.load().memory(MemoryScope::Project);
            scope.spawn(move || {
                for index in 0..each {
                    memory.save(&format!("note {writer} {index}"), "x", Author::Model).unwrap();
                }
            });
        }
    });
    let (notes, problems) = world.load().memory(MemoryScope::Project).notes();
    assert_eq!((notes.len(), problems), (10 * each, vec![]));
}

/// AGENT-336: what the person wrote into the list stays.
#[test]
fn a_persons_edit_is_kept() {
    let world = World::new();
    let memory = world.load().memory(MemoryScope::Project);
    memory.save("one", "x", Author::Model).unwrap();
    let list = fs::read_to_string(memory.index_file()).unwrap();
    fs::write(memory.index_file(), format!("My own words.\n{list}\nMore words.\n")).unwrap();
    memory.save("two", "x", Author::Model).unwrap();
    let list = fs::read_to_string(memory.index_file()).unwrap();
    assert!(list.starts_with("My own words.\n") && list.ends_with("More words.\n"), "{list}");
    assert!(list.find("[two]") < list.find("[one]"));
}

/// AGENT-341: off means no text in the request and nothing on the disk.
#[test]
fn switched_off_is_off() {
    let world = World::new();
    world.load().memory(MemoryScope::User).save("one", "x", Author::Person).unwrap();
    world.user(r#"{"memory": {"enabled": false}}"#);
    let config = world.load();
    assert_eq!(config.memory_prompt(), "");
    let memory = config.memory(MemoryScope::Project);
    assert!(matches!(memory.save("two", "x", Author::Model), Err(MemoryError::Off)));
    assert!(!memory.folder().exists());
}

/// AGENT-342: one broken file is named and the rest is there.
#[test]
fn broken_notes_are_named() {
    let world = World::new();
    let memory = world.load().memory(MemoryScope::Project);
    let (gone, _) = memory.save("gone", "x", Author::Person).unwrap();
    memory.save("good", "x", Author::Person).unwrap();
    fs::remove_file(memory.folder().join(format!("{}.md", gone.name))).unwrap();
    fs::write(memory.folder().join("bad.md"), "---\na: 1\na: 2\n---\nx").unwrap();
    fs::write(memory.folder().join("plain.md"), "Written by hand.\nMore.").unwrap();
    let (notes, problems) = memory.notes();
    assert_eq!(
        notes.iter().map(|note| note.summary.as_str()).collect::<Vec<_>>(),
        ["good", "Written by hand."]
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
}

/// AGENT-339: a worktree's notes are the project's. AGENT-338: a moved project finds its own.
#[test]
fn notes_follow_the_project() {
    let world = World::new();
    world.write("project/.git/config", "[core]\n[remote \"origin\"]\n\turl = git@github.com:Acme/Tool.git\n");
    let entry = world.at("project/.git/worktrees/a");
    world.write("tree/.git", format!("gitdir: {}\n", entry.display()));
    world.write("project/.git/worktrees/a/gitdir", format!("{}\n", world.at("tree/.git").display()));
    let tree = Config::load(world.options_in("tree")).unwrap();
    tree.memory(MemoryScope::Project).save("from the tree", "x", Author::Model).unwrap();
    assert_eq!(world.load().memory(MemoryScope::Project).notes().0.len(), 1);

    world.write("clone/.git/HEAD", "ref: x\n");
    world.write("clone/.git/config", "[remote \"origin\"]\n url = https://me:pw@github.com/acme/tool\n");
    let clone = Config::load(world.options_in("clone")).unwrap().memory(MemoryScope::Project);
    assert_eq!(clone.moved_from(), None, "the first one is still in use");
    fs::rename(world.at("project"), world.at("moved")).unwrap();
    let moved = Config::load(world.options_in("moved")).unwrap().memory(MemoryScope::Project);
    assert!(moved.notes().0.is_empty());
    let old = moved.moved_from().unwrap();
    moved.adopt(&old).unwrap();
    assert_eq!(moved.notes().0[0].summary, "from the tree");
}

/// CC-698: an agent's own notes.
#[test]
fn an_agent_has_its_own_notes() {
    let world = World::new();
    let config = world.load();
    config.agent_memory("reviewer", MemoryScope::Project).save("a", "x", Author::Model).unwrap();
    assert!(config.memory(MemoryScope::Project).notes().0.is_empty());
    assert_eq!(config.agent_memory("reviewer", MemoryScope::Project).notes().0.len(), 1);
}

#[cfg(unix)]
#[test]
fn notes_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let memory = world.load().memory(MemoryScope::User);
    memory.save("a", "x", Author::Person).unwrap();
    assert_eq!(fs::metadata(memory.folder()).unwrap().permissions().mode() & 0o777, 0o700);
}
