# One image per program, all on the same base. Nothing in it is signed in to anything.
# git, ripgrep and fd are there so that no program stops to fetch them.
FROM node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends ca-certificates fd-find git procps python3 ripgrep >/dev/null \
 && ln -s /usr/bin/fdfind /usr/local/bin/fd \
 && rm -rf /var/lib/apt/lists/*
# A number no person has, because the probe's folder belongs to whoever starts the test.
RUN useradd --create-home --uid 4242 agent
COPY make-project.sh /tmp/
RUN sh /tmp/make-project.sh /work && mkdir /empty && chown -R agent:agent /work /empty && rm /tmp/make-project.sh
ARG PROGRAM
COPY ${PROGRAM}/ /opt/agent/
RUN if [ -f /opt/agent/package-lock.json ]; then cd /opt/agent && npm ci --no-audit --no-fund --loglevel=error && rm -rf ~/.npm; fi
WORKDIR /work
