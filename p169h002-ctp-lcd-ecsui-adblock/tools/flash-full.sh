#!/usr/bin/env bash
# 整片重烧（含文件系统）：擦除整片 16MB flash，写 bootloader、分区表、otadata、app。
# 会清掉 LittleFS 上的 WiFi 凭据、blocklist、自定义域名、封禁列表与更新配置；
# 首次启动时固件会重新格式化 LittleFS。
set -euo pipefail

cd "$(dirname "$0")/.."

PORT="${1:-${PORT:-/dev/ttyACM0}}"
ELF="../target/riscv32imac-unknown-none-elf/release/p169h002-ctp-lcd-ecsui-adblock"

if ! command -v espflash >/dev/null 2>&1; then
  export PATH="/etc/profiles/per-user/blue/bin:$HOME/.cargo/bin:$PATH"
fi

cargo build --release

echo "erasing entire flash (littlefs and all persistent data will be lost)..." >&2
espflash --skip-update-check erase-flash --port "$PORT" --non-interactive

espflash --skip-update-check flash \
  --chip esp32c6 --port "$PORT" --non-interactive \
  --partition-table partitions.csv \
  --target-app-partition ota_0 \
  "$ELF"

espflash --skip-update-check write-bin --port "$PORT" --non-interactive \
  0xe000 boot_app0.bin
espflash --skip-update-check reset --port "$PORT"

echo "full flash complete: bootloader + partition table + otadata + app written; littlefs reformatted on boot"
