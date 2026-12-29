# ferritina

Low on memory? A hosted single-binary second brain for AI coding harnesses.

One Rust binary, one SQLite file: MCP memory tools (`memory_add`, `memory_search`,
`memory_list`, `memory_update`, `memory_delete`, `memory_seed`) over Streamable HTTP,
a REST API, and a mobile-first web UI — served from the same binary, deployed on a
single VPS behind any TLS-terminating proxy.

## Deployment (fresh VPS)

```bash
# 1. Docker (Ubuntu/Debian)
curl -fsSL https://get.docker.com | sh

# 2. Clone
git clone https://github.com/ilteoood/ferritina && cd ferritina

# 3. Configure
cat > .env <<EOF
FERRITINA_ALLOWED_HOSTS=memory.example.com
S3_BUCKET=my-ferritina-backups
AWS_ACCESS_KEY_ID=...
AWS_SECRET_ACCESS_KEY=...
AWS_DEFAULT_REGION=eu-central-1
EOF

# 4. TLS proxy (Caddy) — terminate TLS, reverse-proxy to ferritina
cat > /etc/caddy/Caddyfile <<EOF
memory.example.com {
    reverse_proxy 127.0.0.1:8080
}
EOF
systemctl reload caddy   # or: caddy reload --config /etc/caddy/Caddyfile

# 5. Start
docker compose up -d --build

# 6. Issue the first harness token
docker compose exec ferritina ferritina token issue --name pi
# prints a 64-char hex token; configure it in each harness (see docs/harnesses.md)
```

`compose.yml` runs two services on one named volume (`/data`):

- **ferritina** — the server, healthchecked via `ferritina healthcheck` against `/health`
- **backup** — hourly `sqlite3 .backup` snapshot uploaded to `s3://$S3_BUCKET/ferritina/`;
  retention keeps the last 7 hourly + 7 daily snapshots (prunes everything older than 7 days)

To restore: download a snapshot, replace `/data/ferritina.db` in the volume, restart
the ferritina service.

## Configuration

Env vars (compose `.env`), CLI flags override:

| Variable | Default | Meaning |
|---|---|---|
| `FERRITINA_DB_PATH` | `/data/ferritina.db` | SQLite file (WAL mode; `-wal`/`-shm` siblings live beside it) |
| `FERRITINA_PORT` | `8080` | HTTP port |
| `FERRITINA_ALLOWED_HOSTS` | loopback only | Comma-separated Host allowlist; **must name the public hostname** behind a proxy (DNS-rebinding protection) |

`serve` also takes `--db`, `--port`, `--allowed-hosts`.

## Endpoints

- `GET /health` — no auth; `200` + `{version, db_ok, time}` when the DB answers `SELECT 1`, else `503`.
- `GET /` — the embedded web UI.
- `POST /mcp` — MCP Streamable HTTP endpoint; every request re-checks the bearer token.
- `/api/memories`, `/api/memories/search`, `/api/memories/{id}` — REST API, bearer-authenticated.

All routes except `/health` and `/` require `Authorization: Bearer <token>`.

## Token management

```bash
docker compose exec ferritina ferritina token issue --name pi                # all targets, read+write
docker compose exec ferritina ferritina token issue --name readonly --deny-write   # read-only
docker compose exec ferritina ferritina token issue --name failures-only --targets failure
docker compose exec ferritina ferritina token list
docker compose exec ferritina ferritina token revoke --name pi
```

Tokens are 256-bit random hex, stored only as SHA-256 hashes. Issuance is CLI-only.
