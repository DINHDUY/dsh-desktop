fn main() {
    if std::env::var("PROFILE").as_deref() == Ok("release")
        && std::env::var_os("CARGO_FEATURE_NATIVE_SMOKE").is_some()
    {
        panic!("native-smoke instrumentation must never enter a release installer");
    }
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "status",
            "start",
            "stop",
            "restart",
            "cancel",
            "check_updates",
            "recover_runtime",
            "set_background",
            "get_network_policy",
            "set_network_policy",
            "native_update",
            "take_logs",
            "get_data_mount",
            "set_data_mount",
        ]),
    ))
    .expect("Tauri permission generation failed");
}
