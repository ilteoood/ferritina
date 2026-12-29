#!/bin/sh
set -eu

DB_PATH="${FERRITINA_DB_PATH:-/data/ferritina.db}"
BUCKET="${S3_BUCKET:-}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
SNAPSHOT="/tmp/ferritina-${STAMP}.db"

if [ -z "$BUCKET" ]; then
  echo "S3_BUCKET not set; skipping offsite backup" >&2
  exit 0
fi

sqlite3 "$DB_PATH" ".backup '$SNAPSHOT'"
aws s3 cp "$SNAPSHOT" "s3://${BUCKET}/ferritina/ferritina-${STAMP}.db"
rm -f "$SNAPSHOT"

NOW="$(date -u +%s)"
aws s3 ls "s3://${BUCKET}/ferritina/" | awk '{print $4}' | grep 'ferritina-.*\.db$' | while read -r key; do
  ts="$(printf '%s' "$key" | sed -E 's/ferritina-([0-9]{8}T[0-9]{6})Z\.db$/\1/')"
  [ "$ts" = "$key" ] && continue
  epoch="$(date -u -d "${ts:0:4}-${ts:4:2}-${ts:6:2}T${ts:9:2}:${ts:11:2}:${ts:13:2}Z" +%s 2>/dev/null)" || continue
  age_days=$(( (NOW - epoch) / 86400 ))
  if [ "$age_days" -ge 7 ]; then
    aws s3 rm "s3://${BUCKET}/ferritina/${key}"
  fi
done
