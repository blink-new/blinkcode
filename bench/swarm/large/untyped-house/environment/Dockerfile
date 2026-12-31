FROM python:3.13-slim-bookworm
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends git >/dev/null \
 && pip install -q --no-cache-dir pytest==8.4.2 mypy==1.18.2
COPY project /app
WORKDIR /app
RUN git init -q && git add docs tests workshop && git -c user.name=dev -c user.email=dev@localhost commit -q -m 'start'
