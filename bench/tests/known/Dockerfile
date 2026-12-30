# A program whose start, memory, CPU and output are known, to check the probe against.
FROM python:3.12-slim-bookworm
RUN useradd --create-home --uid 4242 agent && mkdir /work /empty && chown agent /work /empty
COPY program.py /opt/agent/program.py
WORKDIR /work
