# MCP servers that were tried

Of 40 servers people use, **21 work, 18 work as far as one gets without an account, and 1 does not.**

Each went through the whole program: its entry as its own documentation prints it in `.mcp.json`, its line for `mcp add`, its tools in the list, and one harmless call by a scripted model. We have no accounts with them, so what lies behind a sign-in is proved only with a scripted server.

The list is in [servers.toml](../crates/cli/tests/real_servers/servers.toml). It runs before each release, and `scripts/real-servers/run.sh` runs it by hand, as a user who owns nothing. This page is written by `scripts/real-servers/table.py`.

| Server | How | Version | | Why | Also proved |
|---|---|---|---|---|---|
| [filesystem](https://github.com/modelcontextprotocol/servers/tree/main/src/filesystem) | program | 2.6.0 | works | A tool was called and answered. | killed and back, off and on |
| [git](https://github.com/modelcontextprotocol/servers/tree/main/src/git) | program | 2026.12.25 | works | A tool was called and answered. | killed and back, off and on |
| [fetch](https://github.com/modelcontextprotocol/servers/tree/main/src/fetch) | program | 2026.12.25 | works | A tool was called and answered. | killed and back, off and on |
| [memory](https://github.com/modelcontextprotocol/servers/tree/main/src/memory) | program | 2.2.4 | works | A tool was called and answered. | killed and back, off and on |
| [sequential-thinking](https://github.com/modelcontextprotocol/servers/tree/main/src/sequentialthinking) | program | 2.2.2 | works | A tool was called and answered. | killed and back, off and on |
| [time](https://github.com/modelcontextprotocol/servers/tree/main/src/time) | program | 2026.12.25 | works | A tool was called and answered. | killed and back, off and on |
| [everything](https://github.com/modelcontextprotocol/servers/tree/main/src/everything) | program | 2.5.1 | works | A tool was called and answered. | killed and back, off and on, resource attached, picture |
| [everything-http](https://github.com/modelcontextprotocol/servers/tree/main/src/everything) | HTTP |  | works | A tool was called and answered. | killed and back, off and on |
| [everything-sse](https://github.com/modelcontextprotocol/servers/tree/main/src/everything) | SSE |  | works | A tool was called and answered. | killed and back, off and on |
| [playwright](https://github.com/microsoft/playwright-mcp) | program | 0.0.88 | works | A tool was called and answered. | killed and back, off and on |
| [chrome-devtools](https://github.com/ChromeDevTools/chrome-devtools-mcp) | program | 1.17.0 | works | A tool was called and answered. | killed and back, off and on |
| [context7](https://github.com/upstash/context7) | program | 4.9.21 | works | A tool was called and answered. | killed and back, off and on |
| [context7-hosted](https://github.com/upstash/context7) | HTTP |  | works | A tool was called and answered. | off and on |
| [postgres](https://github.com/modelcontextprotocol/servers-archived/tree/main/src/postgres) | program | 0.6.2 | works | A tool was called and answered. | killed and back, off and on |
| [postgres-pro](https://github.com/crystaldba/postgres-mcp) | program | 0.4.0 | works | A tool was called and answered. | killed and back, off and on |
| [redis](https://github.com/redis/mcp-redis) | program | 0.5.1 | works | A tool was called and answered. | killed and back, off and on |
| [microsoft-learn](https://github.com/MicrosoftDocs/mcp) | HTTP |  | works | A tool was called and answered. | off and on |
| [deepwiki](https://docs.devin.ai/work-with-devin/deepwiki-mcp) | HTTP |  | works | A tool was called and answered. | off and on |
| [huggingface](https://github.com/huggingface/hf-mcp-server) | HTTP |  | works | A tool was called and answered. | off and on |
| [aws-docs](https://github.com/awslabs/mcp/tree/main/src/aws-documentation-mcp-server) | program | 1.2.8 | works | A tool was called and answered. | killed and back, off and on |
| [desktop-commander](https://github.com/wonderwhy-er/DesktopCommanderMCP) | program | 0.3.9 | works | A tool was called and answered. | killed and back, off and on |
| [github](https://github.com/github/github-mcp-server) | program |  | partly | It runs and lists its tools. A call reached its service, which wants an account. | killed and back, off and on |
| [github-hosted](https://github.com/github/github-mcp-server) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [puppeteer](https://github.com/modelcontextprotocol/servers-archived/tree/main/src/puppeteer) | program | 2025.5.12 | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [sentry-hosted](https://github.com/getsentry/sentry-mcp) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [linear](https://linear.app/docs/mcp) | program |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [atlassian-sse](https://support.atlassian.com/atlassian-rovo-mcp-server/) | SSE |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [notion](https://github.com/makenotion/notion-mcp-server) | program | 2.7.0 | partly | It runs and lists its tools. A call reached its service, which wants an account. | killed and back, off and on |
| [notion-hosted](https://developers.notion.com/docs/get-started-with-mcp) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [mongodb](https://github.com/mongodb-js/mongodb-mcp-server) | program | 3.6.0 | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [figma](https://github.com/figma/mcp-server-guide) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [figma-context](https://github.com/GLips/Figma-Context-MCP) | program | 0.13.3 | partly | It runs and lists its tools. A call reached its service, which wants an account. | killed and back, off and on |
| [stripe](https://docs.stripe.com/mcp) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [supabase](https://github.com/supabase-community/supabase-mcp) | HTTP |  | partly | It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried. |  |
| [blink](https://github.com/blink-new/blink-plugin) | program | 1.11.0 | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [exa](https://github.com/exa-labs/exa-mcp-server) | HTTP |  | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [tavily](https://github.com/tavily-ai/tavily-mcp) | program | 0.2.22 | partly | It runs and lists its tools. A call reached its service, which wants an account. | killed and back, off and on |
| [firecrawl](https://github.com/firecrawl/firecrawl-mcp-server) | program | 3.47.0 | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [browserbase](https://github.com/browserbase/mcp-server-browserbase) | HTTP |  | partly | It runs and lists its tools. A call needs an account or a service, and wasn't tried. |  |
| [sqlite](https://github.com/modelcontextprotocol/servers-archived/tree/main/src/sqlite) | program | 2025.4.25 | not | It crashes when it starts: it does not fit the present version of the MCP library it asks for. |  |
