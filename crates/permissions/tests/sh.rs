//! Lines for `sh`. That is dash on Debian and Ubuntu, BusyBox in small containers, and Bash on a Mac. So they are read
//! as all of them read them.
#![cfg(unix)]

mod common;

use blinkcode_permissions::{
    Action::{self, Allow},
    PermissionEngine, RuleSet, Shell,
};
use blinkcode_protocol::PermissionMode::Default;
use common::World;

fn decide(world: &World, engine: &PermissionEngine, line: &str) -> Action {
    world.run(engine, Default, line).action
}

/// In a shell of its own, as a line starts it.
fn given_to(shell: &str, line: &str) -> String {
    format!("{shell} -c '{}'", line.replace('\'', r"'\''"))
}

#[test]
fn what_every_sh_reads_alike_is_no_question() {
    let world = World::new();
    let bash = world.engine(RuleSet::new(), false);
    let sh = world.engine(RuleSet::new(), false).with_shell(Shell::Sh);
    for line in [
        "ls &>/dev/null",
        "ls -la src &>> /dev/null; pwd",
        "git status &>/dev/null && git log --oneline -3",
        "if grep -q a README.md &>/dev/null; then ls; else pwd; fi",
        "{ ls; pwd; } &>/dev/null",
        "ls &>/dev/null 2>&1 | head -3",
        "cat README.md 2>/dev/null | head -5",
        "for name in src docs; do ls \"$name\"; done",
        "x=src; ls \"$x\"; echo \"${y:-none}\"",
        "case a in a|b) ls;; *) pwd;; esac",
        "[ -f README.md ] && cat README.md || echo none",
        "show() { ls \"$1\"; }; show src",
        "grep -l '[!a]b' src/*.rs; echo $((1 + 2))",
        "find src -name '*.rs' -exec grep -l main {} +",
        "cat <<'E'\n$x {a,b}\nE",
    ] {
        assert_eq!(decide(&world, &bash, line), Allow, "{line}");
        assert_eq!(decide(&world, &sh, line), Allow, "{line}");
        for shell in ["sh", "bash", "dash", "busybox sh"] {
            assert_eq!(decide(&world, &bash, &given_to(shell, line)), Allow, "{shell}: {line}");
        }
    }
}
