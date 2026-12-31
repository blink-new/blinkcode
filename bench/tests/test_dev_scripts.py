"""The scripts that delete every login must do nothing at all on somebody's own computer."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

SCRIPTS = Path(__file__).resolve().parents[2] / "scripts" / "dev"
MARK = Path("/etc/throwaway-machine")
#: What they would call after the check. Here each one only writes down that it was called, and fails.
TOOLS = ("pkill", "sudo", "git", "curl", "rm", "find", "apt-get", "useradd")


@pytest.fixture
def own_computer(tmp_path):
    """A home folder with a key and a browser, and tools that do no harm if a script goes on by mistake."""
    home, tools = tmp_path / "home", tmp_path / "tools"
    database = b"SQLite format 3\0" + bytes(200)
    things = {
        ".ssh/key": b"a private key",
        ".aws/credentials": b"[default]",
        ".config/some-browser/Local State": b"{}",
        ".config/some-browser/Default/Cookies": database,
        ".config/some-browser/Default/Login Data": database,
    }
    for name, content in things.items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_bytes(content)
    tools.mkdir()
    for name in TOOLS:
        (tools / name).write_text(f'#!/bin/sh\necho "{name} $*" >> "{tmp_path}/called"\nexit 99\n')
        (tools / name).chmod(0o755)
    env = {"HOME": str(home), "PATH": f"{tools}{os.pathsep}/usr/bin{os.pathsep}/bin"}
    return home, things, tmp_path / "called", env


@pytest.mark.skipif(MARK.exists(), reason="this machine is marked as one to throw away")
@pytest.mark.parametrize(
    "words", [["box-setup.sh"], ["no-browser-logins.sh"], ["no-browser-logins.sh", "--look"]], ids=" ".join
)
def test_a_machine_without_the_mark_keeps_everything(own_computer, words):
    home, things, called, env = own_computer
    done = subprocess.run(
        ["bash", str(SCRIPTS / words[0]), *words[1:]], env=env, capture_output=True, text=True, timeout=20
    )
    assert done.returncode == 1
    assert "Nothing was changed" in done.stderr and str(MARK) in done.stderr
    assert not called.exists(), called.read_text()
    left = {str(file.relative_to(home)): file.read_bytes() for file in home.rglob("*") if file.is_file()}
    assert left == things


@pytest.mark.parametrize("name", ["box-setup.sh", "no-browser-logins.sh"])
def test_the_check_comes_before_everything_else(name):
    lines = [line for line in (SCRIPTS / name).read_text().splitlines() if line and not line.startswith("#")]
    assert lines[:2] == ["set -euo pipefail", f"if [ ! -f {MARK} ]; then"]
    assert lines[4:6] == ["  exit 1", "fi"]
