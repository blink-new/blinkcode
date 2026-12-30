# A program whose start, memory, CPU and output are known, to check the probe against.
FROM python:3.12-slim-bookworm
RUN useradd -m -u 1000 node && mkdir /work && chown node /work
COPY program.py /opt/agent/program.py
WORKDIR /work
