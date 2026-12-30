"""Private scripted speed target. It has no network or model credentials."""
from __future__ import annotations
import argparse
import time

parser = argparse.ArgumentParser()
parser.add_argument("--arm", required=True)
parser.add_argument("--calls", type=int, default=24)
parser.add_argument("--stream", action="store_true")
parser.add_argument("--idle", action="store_true")
args = parser.parse_args()
if args.idle:
    print(f"{args.arm} scripted-version", flush=True)
    time.sleep(0.2)
elif args.stream:
    for index in range(args.calls):
        print(f'{{"type":"frame","index":{index}}}', flush=True)
        time.sleep(0.001)
else:
    print(f"{args.arm} scripted-version", flush=True)
