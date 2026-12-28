# Hermes MCP client configuration (issue #3)

## 1. Which "Hermes"?

- `pi-hermes-memory` (npm, chandra447) is a pi extension "Ported from the Hermes agent by Nous Research" (memory store, content scanner, background review loop, prompt fencing). It is a *memory port*, not Hermes itself. Source: https://github.com/chandra447/pi-hermes-memory (README "Credits"); local copy `/root/.pi/agent/npm/node_modules/pi-hermes-memory/README.md`.
- Upstream "Hermes agent" = **Nous Research Hermes Agent**: https://github.com/nousresearch/hermes-agent
- `mungowang/hermes-memo` is "Shared Hermes-style memory for pi and DeepSeek Harness": a core + facades porting pi-hermes-memory v0.9.6 (store at `~/.monkey-harness/hermes-memory`). It is not an MCP client. Source: https://github.com/mungowang/hermes-memo (README).
- DeepSeek Harness is only a second host for the same memory plugin (via pi2dsh): https://chandra447.github.io/pi-hermes-memory/getting-started/

**Conclusion:** "Hermes talks MCP" most plausibly means the Nous Research Hermes Agent, which is a real MCP client. pi-hermes-memory/hermes-memo do not speak MCP (grep of `pi-hermes-memory/src` finds MCP only in child-process tool exclusion: `--exclude-tools mcp__*`). Matteo should confirm if he meant the pi host instead (pi reaches MCP through `pi-mcp-adapter`, a different config).

## 2. Hermes Agent as MCP client, remote Streamable HTTP

Docs: https://hermes-agent.nousresearch.com/docs/user-guide/features/mcp

- Config file `~/.hermes/config.yaml`, top-level key `mcp_servers`, one entry per server; remote servers use `url`, stdio ones use `command`/`args`.
- Streamable HTTP is the default for `url` servers; legacy SSE needs `transport: sse` (troubleshooting section: "a 400/405 on the initialize POST usually means the endpoint speaks SSE only (set `transport: sse`)").
- CLI alternative: `hermes mcp add <name> --url <url>`; test with `hermes mcp test <name>`; reload in a session with `/reload mcp`.

## 3. Per-server auth

- Static header per server: `headers: { Authorization: "Bearer ..." }` (documented example for https://mcp.stripe.com).
- `${VAR}` placeholders are substituted at connect time in `command`, `args`, `url`, `headers`, from process env including `~/.hermes/.env`.
- `hermes mcp add` with bearer prompts stores the token in `~/.hermes/.env` as `MCP_<NAME>_API_KEY`, referenced via `${VAR}` in config.
- OAuth is also supported (`--auth oauth`); not needed for ferritina's bearer tokens.

## Paste-able snippet

`~/.hermes/.env`:
```
FERRITINA_TOKEN=<token>
```
`~/.hermes/config.yaml`:
```yaml
mcp_servers:
  ferritina:
    url: "https://<ferritina-host>/mcp"
    headers:
      Authorization: "Bearer ${FERRITINA_TOKEN}"
```
Then `hermes mcp test ferritina` and `/reload mcp`.

## 4. Fallback seam (not needed)

Because Hermes Agent is an MCP client, no facade is required. If the target were pi-hermes-memory: it stores Markdown (`MEMORY.md`, `USER.md`, `failures.md`, `skills/`) plus `sessions.db` (SQLite FTS5) under `~/.pi/agent/pi-hermes-memory/` and exposes `memory_*` tools from the extension; a ferritina facade would mean replacing those tool handlers, which hermes-memo shows is feasible (agent-agnostic core + thin facade), but it is out of scope given native MCP support.

## Unverified

- Exact default transport selection when `transport` is omitted was inferred from the troubleshooting text, not a dedicated config-reference row.
- Not tested against a running ferritina instance.
