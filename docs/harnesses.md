# Harness configurations

Each MCP-capable harness points at the hosted instance with one entry. All three use
the same URL and the same bearer token; only the config syntax differs.

Issue the token on the server first (see README):

```bash
docker compose exec ferritina ferritina token issue --name <harness>
```

Set `FERRITINA_URL` to the public endpoint, e.g. `https://memory.example.com/mcp`.
Replace `<TOKEN>` with the issued token (or export it as `FERRITINA_TOKEN` and use
the `${...}` form shown).

## pi

User-level `~/.pi/agent/mcp.json` (project-level `.pi/mcp.json` also works in
trusted projects; a project entry replaces the user entry of the same name):

```json
{
  "mcpServers": {
    "ferritina": {
      "url": "https://memory.example.com/mcp",
      "headers": { "Authorization": "Bearer ${FERRITINA_TOKEN}" },
      "description": "Hosted second brain: add, search, list, update, delete memories"
    }
  }
}
```

Then validate with `pi mcp list`. Tools appear as
`mcp__ferritina__memory_add`, `mcp__ferritina__memory_search`, etc.
Tell the agent: use `memory_search` before starting work and `memory_add` for
durable facts, corrections, and failures.

## Hermes (Nous Research Hermes Agent)

Per the research in issue #3. `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  ferritina:
    url: "https://memory.example.com/mcp"
    headers:
      Authorization: "Bearer ${FERRITINA_TOKEN}"
```

And the token in `~/.hermes/.env`:

```text
FERRITINA_TOKEN=<TOKEN>
```

Then `hermes mcp test ferritina` and `/reload mcp` inside a session. (Streamable
HTTP is the default for `url` servers; if the endpoint ever only speaks legacy SSE,
add `transport: sse`.)

## GitHub Copilot

### VS Code / Copilot Chat — `.vscode/mcp.json`

```json
{
  "servers": {
    "ferritina": {
      "type": "http",
      "url": "https://memory.example.com/mcp",
      "headers": { "Authorization": "Bearer ${input:ferritina-token}" }
    }
  }
}
```

### Copilot CLI — `~/.copilot/mcp-config.json`

```json
{
  "mcpServers": {
    "ferritina": {
      "type": "http",
      "url": "https://memory.example.com/mcp",
      "headers": { "Authorization": "Bearer <TOKEN>" },
      "tools": ["*"]
    }
  }
}
```

Or from the terminal:

```bash
copilot mcp add --transport http \
  --header "Authorization: Bearer <TOKEN>" \
  ferritina https://memory.example.com/mcp
```

Then `copilot mcp get ferritina`.

## Tool guidance for all harnesses

- `memory_search` — before starting work, search by keyword; results are ranked by usage.
- `memory_add` — after a correction, a failure, or a durable decision, store it with the
  right `target` (`memory` | `user` | `project` | `failure`) and, for failures, `category` +
  `failure_reason`.
- `memory_list` — browse by target/category/project; `memory_update` / `memory_delete`
  fix or remove stale entries by id.
- `memory_seed` — bulk import only (see the seeding recipe in issue #10).

## Round-trip check

From each harness: ask the agent to store "ferritina wiring round-trip test" via
`memory_add`, then `memory_search` for "round-trip". A hit from each harness proves
the full path (harness → TLS proxy → bearer middleware → store → FTS5).
