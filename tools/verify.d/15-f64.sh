#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUSTFLAGS="" RUSTDOCFLAGS="" RUSTC_WRAPPER="" RUSTC_WORKSPACE_WRAPPER=""
unset CARGO_ENCODED_RUSTFLAGS CARGO_ENCODED_RUSTDOCFLAGS CLIPPY_CONF_DIR
python3 -I tools/gate/gate.py f64
