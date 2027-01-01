#!/usr/bin/env python3
"""Replay pi-hermes-memory markdown stores into ferritina via the REST API.

Usage:
    python3 scripts/seed.py [--api URL] [--token TOKEN] [--source DIR]

Source defaults to ~/.pi/agent/pi-hermes-memory. Files are parsed into
entry batches (target, category, project, content) and posted as a single
memory_seed call, so the server-side dedupe (target, category, project,
content) makes re-runs idempotent.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.request
import urllib.error

ENTRY_SEPARATOR = "\n§\n"
FAILURE_HEADER = re.compile(r"^\[(?P<category>[a-z/-]+)\]\s*")
METADATA = re.compile(r"\s*<!--\s*created=[^>]*?-->\s*$")
PROJECT_METADATA = re.compile(r"project64=(?P<project>[A-Za-z0-9+/=]+)")

FILE_TARGETS = {
    "MEMORY.md": "memory",
    "USER.md": "user",
    "failures.md": "failure",
}


def decode_project(token: str) -> str | None:
    import base64

    try:
        return base64.b64decode(token).decode("utf-8")
    except Exception:
        return None


def split_entries(text: str) -> list[str]:
    return [entry.strip() for entry in text.split(ENTRY_SEPARATOR) if entry.strip()]


def strip_metadata(entry: str) -> str:
    return METADATA.sub("", entry).strip()


def parse_file(path: str, target: str) -> list[dict]:
    try:
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
    except OSError as error:
        print(f"skip {os.path.basename(path)}: {error}", file=sys.stderr)
        return []

    entries: list[dict] = []
    for raw in split_entries(text):
        category = None
        project = None
        content = raw

        if target == "failure":
            header = FAILURE_HEADER.match(raw)
            if header:
                category = header.group("category").split("/", 1)[0]
                content = raw[header.end() :]

        metadata = METADATA.search(content)
        if metadata:
            project_match = PROJECT_METADATA.search(metadata.group(0))
            if project_match:
                project = decode_project(project_match.group("project"))
            content = strip_metadata(content)

        if not content:
            continue

        entries.append(
            {
                "target": target,
                "category": category,
                "project": project,
                "content": content,
            }
        )
    return entries


def post_seed(api_url: str, token: str, entries: list[dict]) -> dict:
    payload = json.dumps({"entries": entries}).encode("utf-8")
    request = urllib.request.Request(
        f"{api_url.rstrip('/')}/api/memories/seed",
        data=payload,
        headers={
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(request) as response:
            return json.loads(response.read())
    except urllib.error.URLError as error:
        print(f"seed request failed: {error}", file=sys.stderr)
        sys.exit(1)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--api", default=os.environ.get("FERRITINA_API", "http://127.0.0.1:8080"))
    parser.add_argument("--token", default=os.environ.get("FERRITINA_TOKEN", ""))
    parser.add_argument(
        "--source",
        default=os.path.expanduser("~/.pi/agent/pi-hermes-memory"),
    )
    args = parser.parse_args()

    if not args.token:
        print("token required: --token or FERRITINA_TOKEN", file=sys.stderr)
        return 2

    entries: list[dict] = []
    for filename, target in FILE_TARGETS.items():
        path = os.path.join(args.source, filename)
        if not os.path.exists(path):
            print(f"skip {filename}: not found in {args.source}", file=sys.stderr)
            continue
        parsed = parse_file(path, target)
        print(f"{filename}: {len(parsed)} entries (target={target})")
        entries.extend(parsed)

    if not entries:
        print("nothing to seed", file=sys.stderr)
        return 1

    result = post_seed(args.api, args.token, entries)
    print(f"inserted={result['inserted']} duplicates={result['duplicates']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
