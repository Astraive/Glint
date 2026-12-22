#!/usr/bin/env bash
# Fuzz every target for a while, starting from the repository's fixtures (SEC-007).
#
#   scripts/fuzz.sh SECONDS [SEED]      every target, SECONDS each
#   scripts/fuzz.sh --planted-panic     prove that a planted panic is caught
#
# Needs Linux, rustup and cargo-fuzz; see docs/security/fuzzing.md.
set -euo pipefail
cd "$(dirname "$0")/.."

# libFuzzer instrumentation needs nightly. Product code never builds with it.
nightly=nightly-2026-12-15

work=$(mktemp -d)
planted=tests/fuzz-regressions/manifest/planted-now
trap 'rm -rf "$work" "$planted"' EXIT
targets=(manifest profile profile_lock archive)
# A hang is an input that takes 10 s; no single allocation may pass 64 MiB,
# above every limit the checks configure.
limits=(-timeout=10 -malloc_limit_mb=64 -rss_limit_mb=1024 -max_len=65536)

seed_corpus() {
  mkdir "${targets[@]/#/$work/}"
  cp tests/package-fixtures/manifests/valid/* tests/package-fixtures/manifests/invalid/* "$work/manifest"
  local file
  for file in tests/profile-fixtures/*/*.json; do cp "$file" "$work/profile/${file//\//-}"; done
  for file in tests/profile-fixtures/*/*.lock; do cp "$file" "$work/profile_lock/${file//\//-}"; done
  # The hostile archives (PKG-002) exist only while their tests run.
  GLINT_FUZZ_SEED_DIR="$work/archive" cargo test --locked --quiet -p glint-package --test security --test references
  find "$work/archive" -size +64k -delete
  local target
  for target in "${targets[@]}"; do
    if [ -d "tests/fuzz-regressions/$target" ]; then cp "tests/fuzz-regressions/$target/"* "$work/$target"; fi
    echo "$target: $(find "$work/$target" -type f | wc -l) seeds"
  done
}

# The input behind a failure may be an undisclosed vulnerability and CI logs are
# public: show where it failed, never the bytes. libFuzzer's own output has them.
show_failure() {
  grep -E 'panicked at|^SUMMARY|^error|ERROR: ' "$work/log" || true
  echo "FAIL: $1"
  echo "Do not open a public issue; follow docs/security/fuzzing.md."
}

fuzz_all() {
  local seconds=$1 seed=$2 target failed=0
  seed_corpus
  for target in "${targets[@]}"; do
    echo "== $target: $seconds s, seed $seed"
    if (cd fuzz && cargo "+$nightly" fuzz run "$target" "$work/$target" -- \
      "${limits[@]}" -max_total_time="$seconds" -seed="$seed" -print_final_stats=1) >"$work/log" 2>&1; then
      grep -E '^(Done|stat::)' "$work/log"
    else
      failed=1
      show_failure "$target. The input is in fuzz/artifacts/$target/ of a local run with: scripts/fuzz.sh $seconds $seed"
    fi
  done
  return "$failed"
}

planted_panic() {
  mkdir "$work/manifest"
  cp tests/package-fixtures/manifests/valid/* "$work/manifest"
  rm -rf fuzz/artifacts/manifest

  if (cd fuzz && cargo "+$nightly" fuzz run --features planted-panic manifest "$work/manifest" -- \
    "${limits[@]}" -max_total_time=300) >"$work/log" 2>&1; then
    echo "FAIL: the fuzzer did not find the planted panic"
    return 1
  fi
  grep '^planted panic$' "$work/log" || { show_failure "the fuzzer found something else than the planted panic"; return 1; }
  (cd fuzz && cargo "+$nightly" fuzz tmin --features planted-panic --runs 20000 manifest artifacts/manifest/crash-* -- \
    -max_total_time=60) >"$work/log" 2>&1 || true
  local minimised
  minimised=$(find fuzz/artifacts/manifest -name 'minimized-from-*' -printf '%s %p\n' | sort -n | head -1 | cut -d' ' -f2)
  [ -n "$minimised" ] || { show_failure "the input was not minimised"; return 1; }
  # Minimising may have drifted to another crash, whose input must stay private.
  (cd fuzz && cargo "+$nightly" fuzz run --features planted-panic manifest "../$minimised") >"$work/log" 2>&1 || true
  grep -q '^planted panic$' "$work/log" || { show_failure "the minimised input does not trigger the planted panic"; return 1; }
  echo "found and minimised to $(stat -c %s "$minimised") bytes:"
  cat "$minimised"
  echo

  # As a committed regression it fails while the defect exists and passes after.
  cp "$minimised" "$planted"
  local replay=(cargo test --locked -p glint-tests --test fuzz-regressions)
  if "${replay[@]}" --features planted-panic -- --exact committed_crashers_stay_fixed >"$work/log" 2>&1; then
    echo "FAIL: the replay suite missed the planted panic"
    return 1
  fi
  # The replay stops at the first panic: it must be this input's.
  if ! grep '^planted panic$' "$work/log" || [[ $(grep '^manifest: ' "$work/log" | tail -1) != */planted-now ]]; then
    show_failure "the replay suite did not fail on the minimised input"
    return 1
  fi
  "${replay[@]}"
  echo "PASS: the planted panic is found, minimised and replayed"
}

case "${1:-}" in
  --planted-panic | [1-9]*) rustup toolchain install "$nightly" --profile minimal ;;
  *)
    sed -n '4,5s/^# *//p' "$0" >&2
    exit 2
    ;;
esac
if [ "$1" = --planted-panic ]; then
  planted_panic
else
  fuzz_all "$1" "${2:-$((RANDOM + 1))}"
fi
