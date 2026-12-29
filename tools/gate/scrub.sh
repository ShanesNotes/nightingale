# Cargo takes the first flag source it finds, so setting RUSTFLAGS shuts out a host config's
# `--cap-lints allow` (which would silently disable forbid) and target-cpu overrides while still
# allowing Linux clang+mold linking when clang can actually resolve ld.mold. Exporting empty
# RUSTC_WRAPPER overrides a host config's rustc-wrapper (unset falls back to ~/.cargo/config.toml).
# Unsetting NEXTEST_* prevents host env overrides from filtering tests. RUSTC_BOOTSTRAP would admit
# #![feature] and with it the unstable float methods the bans probe does not classify;
# UPDATE_EXPECT would rewrite a trace.
if [ "$(uname -s)" = Linux ] && command -v clang >/dev/null 2>&1 \
  && [ -x "$(clang -print-prog-name=ld.mold 2>/dev/null || true)" ]; then
  export RUSTFLAGS="-C linker=clang -C link-arg=-fuse-ld=mold"
else
  export RUSTFLAGS=""
fi
export RUSTDOCFLAGS="" RUSTC_WRAPPER="" RUSTC_WORKSPACE_WRAPPER=""
unset CARGO_ENCODED_RUSTFLAGS CARGO_ENCODED_RUSTDOCFLAGS CLIPPY_CONF_DIR RUSTC_BOOTSTRAP \
  UPDATE_EXPECT
for _ng_v in "${!NEXTEST_@}"; do
  unset "$_ng_v"
done
unset _ng_v
