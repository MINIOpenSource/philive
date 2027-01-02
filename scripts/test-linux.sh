#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:/usr/local/go/bin:$PATH"
SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "$SRC_DIR" == /mnt/* ]]; then
  WORK_DIR="/tmp/philive-linux-test"
  mkdir -p "$WORK_DIR"
  rsync -a --delete \
    --exclude='target' \
    --exclude='release' \
    --exclude='.git' \
    --exclude='core/prpr-avc/static-lib' \
    --exclude='platforms/ohos/entry/build' \
    --exclude='platforms/ohos/.hvigor' \
    --exclude='platforms/ohos/oh_modules' \
    --exclude='platforms/android/build*' \
    "$SRC_DIR/" "$WORK_DIR/"
  mkdir -p "$WORK_DIR/core/prpr-avc/static-lib"
  if [ -d "$SRC_DIR/core/prpr-avc/static-lib/x86_64-unknown-linux-gnu" ]; then
    rsync -a "$SRC_DIR/core/prpr-avc/static-lib/x86_64-unknown-linux-gnu" "$WORK_DIR/core/prpr-avc/static-lib/"
  fi
  cd "$WORK_DIR"
else
  cd "$SRC_DIR"
fi

bash scripts/build-minimal-ffmpeg.sh x86_64-unknown-linux-gnu

if command -v go >/dev/null 2>&1; then
  echo "==> [Linux] Go relay vet & unit tests..."
  (cd apps/bili-relay && go vet ./... && go test -v -race ./...)
fi

echo "==> [Linux] Workspace check..."
cargo check --workspace --exclude prpr-weblive --tests

echo "==> [Linux] PLU CLI help smoke check..."
cargo run -p philive-unified -- --help >/dev/null

echo "==> [Linux] Rust unit & l10n tests..."
cargo test -p prpr --features "server client log" --lib
cargo test -p prpr --test l10n
cargo test -p prpr-l10n -p prpr-auto-offset -p philive

echo "==> [Linux] Network stability & StudioBus integration tests..."
cargo test -p prpr --features "server client" --test network_stability -- --nocapture

echo "LINUX_ALL_TESTS_PASSED"
