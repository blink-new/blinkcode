"""A model that answers every prompt with "Went on.", and ends the program that asks it "be killed"."""

import json
import os
import subprocess
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def head(self, kind):
        self.send_response(200)
        self.send_header("content-type", kind)
        self.end_headers()

    def do_GET(self):
        self.head("application/json")
        # Under /api/ Blink says which plan somebody has.
        data = {"plan": "pro"} if self.path.startswith("/api/") else [{"id": "test", "object": "model"}]
        self.wfile.write(json.dumps({"object": "list", "data": data}).encode())

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["content-length"])))
        said = json.dumps(asked["messages"])
        # One line for each request: what the trial looks for in it.
        with open(sys.argv[1], "a") as log:
            log.write(said + "\n")
        if "be killed" in json.dumps(asked["messages"][-1]):
            subprocess.run(["pkill", "-9", "-u", str(os.getuid()), "-x", "blinkcode"])
            time.sleep(600)
        self.head("text/event-stream")
        for delta, why in [({"role": "assistant", "content": "Went on."}, None), ({}, "stop")]:
            choice = {"index": 0, "delta": delta, "finish_reason": why}
            part = {"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "test", "choices": [choice]}
            self.wfile.write(f"data: {json.dumps(part)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


ThreadingHTTPServer(("127.0.0.1", 18413), Model).serve_forever()
