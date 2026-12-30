"""Does exactly what test_probe.py expects of it. It pretends to be an agent; it is never published as one."""

import json
import os
import sys
import termios
import threading
import time
import tty
import urllib.request

if "--version" in sys.argv:
    time.sleep(0.2)
    print("known 1.0")
    sys.exit()

SLOW_START, HELD_MB, HELPER_MB, CPU_SHARE = 0.4, 60, 40, 0.20
URL = os.environ["KNOWN_URL"]
TOOLS = [
    {
        "type": "function",
        "function": {"name": "bash", "parameters": {"properties": {"command": {"type": "string"}}}},
    }
]


def hold(megabytes):
    block = bytearray(megabytes << 20)
    block[::4096] = b"x" * len(block[::4096])
    return block


# A helper that leaves the family: its memory must still be counted.
if os.fork() == 0:
    os.setsid()
    if os.fork() == 0:
        kept = hold(HELPER_MB)
        time.sleep(600)
    os._exit(0)
os.wait()


def has_power():
    """Whether the folder of the probe is open, or any capability of the container is left."""
    with open("/proc/self/status") as file:
        status = dict(line.split(":\t", 1) for line in file if ":\t" in line)
    return (
        os.access("/bench", os.R_OK | os.X_OK)
        or int(status["CapEff"], 16)
        or status["NoNewPrivs"].strip() != "1"
    )


sys.stdout.write("known program" + (" has POWER" if has_power() else "") + "\r\n")
sys.stdout.flush()
time.sleep(SLOW_START)
kept = hold(HELD_MB)
tty.setraw(0)
# Ask the terminal something; a terminal that never answers would hold up the start.
sys.stdout.write("\x1b[c")
sys.stdout.flush()
answer = b""
while not answer.endswith(b"c"):
    answer += os.read(0, 1)
termios.tcflush(0, termios.TCIFLUSH)


def burn():
    while True:
        until = time.thread_time() + 0.02
        while time.thread_time() < until:
            pass
        time.sleep(0.02 / CPU_SHARE - 0.02)


def tick():
    while True:
        time.sleep(0.1)
        sys.stdout.write("\x1b7\x1b8" + "\x1b[0m" * 4)  # 20 bytes that draw nothing
        sys.stdout.flush()


#: Until then it takes letters and ignores Enter, as Codex CLI does while it is still starting.
READY_AT = time.monotonic() + 1.5

threading.Thread(target=burn, daemon=True).start()
threading.Thread(target=tick, daemon=True).start()


def ask(messages):
    body = {"model": "m", "stream": True, "messages": messages, "tools": TOOLS}
    request = urllib.request.Request(f"{URL}/chat/completions", json.dumps(body).encode())
    text, call = "", {"name": "", "arguments": ""}
    with urllib.request.urlopen(request) as reply:
        for line in reply:
            if not line.startswith(b"data: {"):
                continue
            for choice in json.loads(line[6:])["choices"]:
                delta = choice["delta"]
                if delta.get("content"):
                    text += delta["content"]
                    sys.stdout.write(delta["content"].replace("\n", "\r\n"))
                    sys.stdout.flush()
                for piece in delta.get("tool_calls", []):
                    for key in call:
                        call[key] += piece["function"].get(key, "")
    return text, call


line = ""
while True:
    key = os.read(0, 1)
    if key == b"\r" and time.monotonic() > READY_AT:
        messages = [{"role": "user", "content": line}]
        while True:
            text, call = ask(messages)
            if not call["name"]:
                break
            command = json.loads(call["arguments"])["command"]
            number = command[-6:-4]
            messages.append(
                {"role": "assistant", "tool_calls": [{"id": number, "type": "function", "function": call}]}
            )
            messages.append({"role": "tool", "tool_call_id": number, "content": f"note {number} line 80"})
        line = ""
    elif key == b"\r":
        pass
    elif key == b"\x7f":
        if line:
            line = line[:-1]
            sys.stdout.write("\b \b")
    else:
        line += key.decode()
        sys.stdout.write(key.decode())
    sys.stdout.flush()
