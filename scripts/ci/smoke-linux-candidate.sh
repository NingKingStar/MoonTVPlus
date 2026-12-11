#!/usr/bin/env bash
set -euo pipefail

image="${1:?candidate image tag required}"
output="${2:?existing evidence directory required}"
probe="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/smoke-linux-candidate.mjs"
redis_image='redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe'
prefix="moontv-smoke-$(openssl rand -hex 8)"
network="$prefix"
app="$prefix-app"
redis="$prefix-redis"
fixtures="$prefix-fixtures"
export USERNAME=isolated-ci-owner
export PASSWORD="$(openssl rand -hex 24)"
export REDIS_URL=redis://redis:6379/0
export NEXT_PUBLIC_STORAGE_TYPE=redis

cleanup() {
  local status=$?
  for container in "$app" "$fixtures" "$redis"; do
    if docker container inspect "$container" >/dev/null 2>&1; then
      docker logs "$container" > "$output/container-${container##*-}.log" 2>&1 || true
      docker rm -f "$container" >/dev/null || true
    fi
  done
  docker network rm "$network" >/dev/null 2>&1 || true
  return "$status"
}
trap cleanup EXIT

docker pull --platform linux/amd64 "$redis_image"
docker network create --internal "$network" >/dev/null
docker run -d --name "$redis" --network "$network" --network-alias redis \
  "$redis_image" redis-server --save "" --appendonly no >/dev/null
docker run -d --name "$fixtures" --network "$network" --network-alias fixtures \
  --mount "type=bind,source=$probe,target=/probe.mjs,readonly" \
  --entrypoint node "$image" /probe.mjs fixtures >/dev/null

for attempt in {1..30}; do
  if [[ "$(docker exec "$redis" redis-cli ping 2>/dev/null || true)" == PONG ]]; then break; fi
  sleep 1
done
test "$(docker exec "$redis" redis-cli ping)" = PONG

settings="$(docker run --rm --network none \
  --mount "type=bind,source=$probe,target=/probe.mjs,readonly" \
  --entrypoint node "$image" /probe.mjs config)"
export INIT_CONFIG="$(jq -c .config <<< "$settings")"
export DESKTOP_GUEST_SOURCE_KEYS="$(jq -r .keys <<< "$settings")"
docker run -d --name "$app" --network "$network" --network-alias app \
  --env USERNAME --env PASSWORD --env REDIS_URL --env NEXT_PUBLIC_STORAGE_TYPE \
  --env INIT_CONFIG --env DESKTOP_GUEST_SOURCE_KEYS \
  --env CRON_PASSWORD= --env CONFIG_SUBSCRIPTION_URL= --env TELEGRAM_BOT_ENABLED=false \
  --env HOME_HERO_DIR=/tmp/moontv-hero \
  "$image" >/dev/null

docker run --rm --network "$network" --env USERNAME --env PASSWORD \
  --mount "type=bind,source=$probe,target=/probe.mjs,readonly" \
  --entrypoint node "$image" /probe.mjs probe
docker exec "$redis" redis-cli --raw LRANGE "u:$USERNAME:sh" 0 -1 |
  grep -Fxq ci-candidate-redis-search
echo 'Redis search history persisted in the isolated instance'
