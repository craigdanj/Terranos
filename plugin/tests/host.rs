//! Drives the plugin through the CLAP ABI (no window): params, audio, host
//! tempo → arp timing, state save/load. The editor is covered by
//! `cargo run -p terranos-clap --example host_check -- --gui shot.png`.

#[path = "../examples/host_check.rs"]
mod host_check;

#[test]
fn clap_contract() {
    host_check::run(None);
}
