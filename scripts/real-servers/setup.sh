#!/usr/bin/env bash
# What the real MCP servers need: databases with fruit in them, a browser, and GitHub's program.
set -euo pipefail
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq postgresql redis-server >/dev/null
sudo service postgresql start >/dev/null
sudo service redis-server start >/dev/null || true
cd /tmp
sudo -u postgres psql -qtAc "select 1 from pg_roles where rolname='fruit'" | grep -q 1 || {
  sudo -u postgres psql -qc "create role fruit login password 'fruit'"
  sudo -u postgres createdb -O fruit fruit
  PGPASSWORD=fruit psql -qh 127.0.0.1 -U fruit fruit -c "create table fruits (name text); insert into fruits values ('four cherries')"
}
command -v uvx >/dev/null || curl -LsSf https://astral.sh/uv/0.9.26/install.sh | sudo env UV_INSTALL_DIR=/usr/local/bin sh >/dev/null
command -v google-chrome >/dev/null || { echo "google-chrome is needed" >&2; exit 1; }
command -v github-mcp-server >/dev/null || {
  curl -fsSL https://github.com/github/github-mcp-server/releases/download/v2.4.2/github-mcp-server_Linux_x86_64.tar.gz |
    sudo tar xz -C /usr/local/bin github-mcp-server
}
echo "ready: node $(node --version), $(uv --version), $(google-chrome --version)"
