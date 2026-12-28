//! Read-only compose preparation for inspecting release isolation without starting resources.
fn main() {
    let file = std::env::args_os().nth(1).expect("provide manifest.json");
    let release: sandbox_controller::manifest::Release =
        serde_json::from_slice(&std::fs::read(file).expect("read manifest"))
            .expect("parse manifest");
    print!(
        "{}",
        sandbox_controller::compose::prepare(
            &release,
            "diagnostic",
            49231,
            249,
            &sandbox_controller::compose::NetworkPolicy::default(),
            None,
            &[],
        )
        .expect("prepare compose")
    );
}
