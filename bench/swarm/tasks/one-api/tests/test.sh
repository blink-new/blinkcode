#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cd /app || exit 1
export PYTHONPATH=/app PYTHONDONTWRITEBYTECODE=1
if python -m pytest -q -p no:cacheprovider -c /dev/null --rootdir=/tests /tests; then reward=1; else reward=0; fi
echo "$reward" > /logs/verifier/reward.txt
