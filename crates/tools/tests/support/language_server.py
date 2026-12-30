"""A small language server for tests. Every line with BAD in it is an error."""

import json
import sys
import time


def read():
    length = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            sys.exit(0)
        if line == b"\r\n":
            return json.loads(sys.stdin.buffer.read(length))
        name, value = line.split(b":")
        if name.lower() == b"content-length":
            length = int(value)


def write(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
    sys.stdout.buffer.flush()


mode = sys.argv[1]
print("a greeting", flush=True)
if mode == "broken":
    sys.exit(1)
texts, errors = {}, {}
while True:
    message = read()
    method, params = message.get("method"), message.get("params", {})
    if method == "initialize":
        if mode == "slow":
            time.sleep(1.5)
        write({"id": message["id"], "result": {"capabilities": {"diagnosticProvider": {}} if mode == "offers" else {}}})
        write({"id": "ask", "method": "workspace/configuration", "params": {"items": [{}, {}]}})
    elif message.get("id") == "ask":
        assert len(message["result"]) == 2
    elif method in ("textDocument/didOpen", "textDocument/didChange"):
        document = params["textDocument"]
        text = document.get("text") or params.get("contentChanges", [{"text": ""}])[0]["text"]
        texts[document["uri"]] = (document["version"], text)
        # A name that is missing in one file is an error in all the others.
        everything = "\n".join(text for _, text in texts.values())
        for uri, (version, text) in texts.items():
            found = []
            for number, line in enumerate(text.splitlines()):
                place = {"start": {"line": number, "character": 0}, "end": {"line": number, "character": 1}}
                if "BAD" in line:
                    found.append({"range": place, "severity": 1, "message": "this is\nbad"})
                if "WARN" in line:
                    found.append({"range": place, "severity": 2, "message": "only a warning"})
                if "use thing" in line and "def thing" not in everything:
                    found.append({"range": place, "message": "unknown thing"})
            if mode in ("asked", "offers"):
                errors[uri] = found
                continue
            told = {"uri": uri, "version": version, "diagnostics": found}
            if mode == "busy":
                write({"method": "textDocument/publishDiagnostics", "params": {**told, "diagnostics": []}})
                write({"method": "$/progress", "params": {"token": "check", "value": {"kind": "begin", "title": "x"}}})
                time.sleep(0.8)
                write({"method": "$/progress", "params": {"token": "check", "value": {"kind": "end"}}})
            write({"method": "textDocument/publishDiagnostics", "params": told})
    elif method == "textDocument/diagnostic":
        write({"id": message["id"], "result": {"kind": "full", "items": errors[params["textDocument"]["uri"]]}})
