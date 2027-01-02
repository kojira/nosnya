#!/usr/bin/env bash
# Tests of the Rust core. On macOS also fails when they leave named semaphores behind
# (scripts/core-test/semaphores.c). Arguments go to `cargo test`.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
if [ "$(uname)" = Darwin ]; then
  clang -Wall -Werror -dynamiclib scripts/core-test/semaphores.c -o "$OUT/semaphores.dylib"
  clang -Wall -Werror -DCHECK scripts/core-test/semaphores.c -o "$OUT/semaphores-left"
  # set for the tests only: macOS takes DYLD_* away from what system programs start
  host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
  export "CARGO_TARGET_${host}_RUNNER=/usr/bin/env DYLD_INSERT_LIBRARIES=$OUT/semaphores.dylib SEMAPHORE_LIST=$OUT/list"
fi
failed=0
(cd core && cargo test --quiet "$@" >"$OUT/log" 2>&1) || failed=1
if [ $failed = 1 ]; then
  grep -E "panicked|FAILED|^    [a-z_:]+$|^error" -A2 "$OUT/log" | tail -60 || true
else
  tail -3 "$OUT/log"
fi
if [ -x "$OUT/semaphores-left" ]; then
  "$OUT/semaphores-left" "$OUT/list" || { echo "== FAILED: semaphores"; failed=1; }
fi
exit $failed
