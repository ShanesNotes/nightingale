# Cargo takes the first flag source it finds, so setting RUSTFLAGS shuts out a host config's
# `--cap-lints allow` (which would silently disable forbid) and target-cpu overrides while still
# allowing Linux clang+mold linking. Exporting empty RUSTC_WRAPPER overrides a host config's
# rustc-wrapper (unset falls back to ~/.cargo/config.toml). RUSTC_BOOTSTRAP would admit #![feature]
# and with it the unstable float methods the bans probe does not classify; UPDATE_EXPECT would
# rewrite a trace.
if [ "$(uname -s)" = Linux ] && command -v clang >/dev/null 2>&1 && command -v mold >/dev/null 2>&1; then
  export RUSTFLAGS="-C linker=clang -C link-arg=-fuse-ld=mold"
else
  export RUSTFLAGS=""
fi
export RUSTDOCFLAGS="" RUSTC_WRAPPER="" RUSTC_WORKSPACE_WRAPPER=""
unset CARGO_ENCODED_RUSTFLAGS CARGO_ENCODED_RUSTDOCFLAGS CLIPPY_CONF_DIR RUSTC_BOOTSTRAP \
  UPDATE_EXPECT
