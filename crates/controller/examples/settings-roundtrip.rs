// Scratch: reproduce the Settings flow against a copy of the live dev store.
use sandbox_controller::{
    compose::{AllowedEndpoint, NetworkPolicy, Protocol},
    lifecycle::Controller,
    runtime::Delivery,
    storage::Store,
    updates::UpdateConfig,
};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from("/tmp/dsh-settings-roundtrip");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let live = std::env::var("HOME").unwrap()
        + "/Library/Application Support/io.deepseek.sandbox.desktop/settings.json";
    std::fs::create_dir_all(dir.join("data"))?;
    std::fs::copy(&live, dir.join("data").join("settings.json"))?;
    let store = Store::open(dir.join("data"), dir.join("cache"))?;
    let mut controller = Controller::new(
        store,
        PathBuf::from("resources/releases"),
        Delivery::default(),
        UpdateConfig::default(),
        true,
    )?;
    println!(
        "initial restart_required={} phase={:?}",
        controller.status.restart_required, controller.status.phase
    );
    // Exactly what the UI sends after Convert -> Add -> Save for the
    // pending "LLM Host" 100.68.97.86/32 entry.
    let policy = NetworkPolicy {
        additional_blocks: vec![],
        allowed_endpoints: vec![],
        cgnat_endpoints: vec![AllowedEndpoint {
            address: "100.68.97.86/32".into(),
            protocol: Protocol::Tcp,
            ports: vec![443],
            label: Some("LLM Host".into()),
        }],
    };
    controller.set_network_policy(policy.clone())?;
    println!(
        "saved; restart_required={}",
        controller.status.restart_required
    );
    drop(controller);
    // Reopen the store: does the change persist?
    let store = Store::open(dir.join("data"), dir.join("cache"))?;
    let controller = Controller::new(
        store,
        PathBuf::from("resources/releases"),
        Delivery::default(),
        UpdateConfig::default(),
        true,
    )?;
    println!(
        "reloaded endpoints={:?}",
        controller.settings.network_policy.cgnat_endpoints
    );
    Ok(())
}
