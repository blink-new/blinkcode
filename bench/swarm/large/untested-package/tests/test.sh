#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cd /app || exit 1
export PYTHONPATH=/app PYTHONDONTWRITEBYTECODE=1
python /tests/check.py /app /logs/verifier/reward.txt
