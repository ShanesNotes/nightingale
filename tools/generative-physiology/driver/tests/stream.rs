use std::process::Command;

#[test]
fn loopback_clients_read_the_recorded_observations_at_each_pace() {
    let status = Command::new("python3")
        .args(["-I", "tests/stream.py", env!("CARGO_BIN_EXE_gp-driver")])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .expect("the standard library protocol client");
    assert!(status.success(), "{status}");
}
