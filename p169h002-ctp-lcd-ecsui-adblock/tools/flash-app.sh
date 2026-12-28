#!/usr/bin/env bash
# 只重写 ota_0 应用区（0x20000）；不擦 flash、不写分区表/otadata/LittleFS。
set -euo pipefail

cd "$(dirname "$0")/.."

PORT="${1:-${PORT:-/dev/ttyACM0}}"
ELF="../target/riscv32imac-unknown-none-elf/release/p169h002-ctp-lcd-ecsui-adblock"
SLOT_SIZE=$((3 * 1024 * 1024))
APP_OFFSET=0x20000

if ! command -v espflash >/dev/null 2>&1; then
  export PATH="/etc/profiles/per-user/blue/bin:$HOME/.cargo/bin:$PATH"
fi

cargo build --release

TMP_BIN="$(mktemp /tmp/adblock-app.XXXXXX.bin)"
trap 'rm -f "$TMP_BIN"' EXIT

espflash --skip-update-check save-image --chip esp32c6 "$ELF" "$TMP_BIN"

SIZE="$(wc -c < "$TMP_BIN")"
if [ "$SIZE" -gt "$SLOT_SIZE" ]; then
  echo "app image too large: ${SIZE} > ${SLOT_SIZE} bytes (ota_0 slot)" >&2
  exit 1
fi

espflash --skip-update-check write-bin \
  --port "$PORT" --non-interactive "$APP_OFFSET" "$TMP_BIN"
espflash --skip-update-check reset --port "$PORT"

echo "flashed app (${SIZE} bytes) at ${APP_OFFSET}; LittleFS untouched"
