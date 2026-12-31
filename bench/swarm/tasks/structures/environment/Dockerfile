FROM node:24-bookworm-slim
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends git >/dev/null
COPY project /app
WORKDIR /app
RUN git init -q && git add package.json structures tests && git -c user.name=dev -c user.email=dev@localhost commit -q -m 'start'
