#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
. tools/gate/scrub.sh
if [ -z "${NG_GATE_CRATES+set}" ]; then
  plan=$(python3 -I tools/gate/gate.py plan full) || { printf '%s\n' "$plan"; exit 1; }
  NG_GATE_CRATES=$(sed -n 's/^crates=//p' <<<"$plan")
fi
phase() {
  local start=$SECONDS
  "${@:2}" || return
  local line="time: 10-rust $1 $((SECONDS - start)) s"
  if [ -n "${NG_GATE_TIMES:-}" ]; then echo "$line" >>"$NG_GATE_TIMES"; else echo "$line"; fi
}
use_nextest() {
  [ "${NG_GATE_NEXTEST:-1}" != 0 ] || return 1
  command -v cargo-nextest >/dev/null 2>&1 || return 1
  local arg
  for arg in "$@"; do
    case "$arg" in --doc | --) return 1 ;; esac
  done
  return 0
}
tested() {
  if use_nextest "${@:2}"; then
    phase "$1" cargo nextest run --locked --config-file /dev/null --user-config-file none --profile default --no-tests=pass "${@:2}" || return
  else
    phase "$1" cargo test --locked "${@:2}" || return
  fi
  python3 -I tools/gate/gate.py tested -- "${@:2}"
}
listed() {
  local out
  mkdir -p target/gate && out=$(mktemp -d target/gate/full-skips.XXXXXX) &&
    cargo test --locked "$@" -- --list >"$out/every" &&
    cargo test --locked "$@" "${skip[@]}" --list >"$out/skipped" &&
    cargo test --locked "$@" -- --list --ignored >"$out/ignored" &&
    python3 -I tools/gate/gate.py full-skips "$out/every" "$out/skipped" "$out/ignored" $NG_GATE_CRATES
}
python3 -I tools/gate/gate.py tested --reset
phase fmt cargo fmt --all --check
pkgs=()
for crate in $NG_GATE_CRATES; do
  pkgs+=(-p "$crate")
done
if [ ${#pkgs[@]} -gt 0 ]; then
  phase clippy cargo clippy --locked --all-targets "${pkgs[@]}" -- -D warnings
  skip=() ignored=()
  if [ "${NG_GATE_MODE:-}" != changed ]; then
    skips=$(python3 -I tools/gate/gate.py full-skips) || { printf '%s\n' "$skips"; exit 1; }
    skip=(-- --include-ignored --exact)
    for name in $skips; do skip+=(--skip "$name"); done
  fi
  if [ "${NG_GATE_MODE:-}" = full ]; then
    ignored=("${skip[@]}")
    phase build cargo test --locked "${pkgs[@]}" --no-run
    phase full-skips listed "${pkgs[@]}"
  fi
  if [ -n "${NG_GATE_FIRST:-}" ]; then
    first=() rest=()
    for name in $NG_GATE_FIRST; do first+=(--test "$name"); done
    for name in ${NG_GATE_REST:-}; do rest+=(--test "$name"); done
    tested "test first" "${pkgs[@]}" "${first[@]}" "${ignored[@]}"
    tested test "${pkgs[@]}" --lib "${rest[@]}" "${ignored[@]}"
    tested "test doc" "${pkgs[@]}" --doc "${ignored[@]}"
  else
    tested test "${pkgs[@]}" "${ignored[@]}"
    if use_nextest "${pkgs[@]}" "${ignored[@]}"; then
      phase "test doc" cargo test --locked "${pkgs[@]}" --doc
    fi
  fi
  [ "${NG_GATE_MODE:-}" = full ] || [ "${NG_GATE_MODE:-}" = changed ] || phase full-skips listed "${pkgs[@]}"
fi
for smoke in ${NG_GATE_SMOKE:-}; do
  case " $NG_GATE_CRATES " in
    *" ${smoke%%:*} "*) ;;
    *) tested "smoke $smoke" -p "${smoke%%:*}" --test "${smoke#*:}" ;;
  esac
done
phase doctests python3 -I tools/gate/gate.py doctests
phase codes python3 -I tools/gate/gate.py codes
[ "${NG_GATE_MODE:-}" = changed ] || phase bans python3 -I tools/gate/gate.py bans
[ "${NG_GATE_MODE:-}" = changed ] || phase bench cargo check --locked --manifest-path tools/bench/Cargo.toml
driver=tools/generative-physiology/driver/Cargo.toml
phase driver-fmt cargo fmt --check --manifest-path "$driver"
[ "${NG_GATE_MODE:-}" = changed ] || phase driver-clippy cargo clippy --locked --all-targets --manifest-path "$driver" \
  -- -D warnings
if [ "${NG_GATE_MODE:-}" = full ]; then
  phase driver-test cargo test --locked --manifest-path "$driver" -- --include-ignored
elif [ "${NG_GATE_MODE:-}" != changed ]; then
  phase driver-test cargo test --locked --manifest-path "$driver"
fi
[ "${NG_GATE_MODE:-}" = changed ] || phase driver cargo check --locked --manifest-path "$driver"
phase study python3 -I tools/generative-physiology/gp.py selftest
if [ "${NG_GATE_MODE:-}" = full ]; then
  built="${CARGO_TARGET_DIR:-tools/generative-physiology/driver/target}/release/gp-driver"
  phase study-real bash -c 'cargo build --locked --release --manifest-path "$1" && python3 -I tools/generative-physiology/gp.py selftest --real "$2"' \
    study-real "$driver" "$built"
fi
