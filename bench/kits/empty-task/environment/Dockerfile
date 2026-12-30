# As old as the oldest system it is unpacked into, with what Harbor's adapters would fetch from the system.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends bash ca-certificates curl git nodejs npm procps ripgrep unzip xz-utils >/dev/null
WORKDIR /root
