//! Instrumentation compiled only in debug native acceptance builds, never release installers.
use crate::{AppState, product, snapshot};
use sandbox_controller::{
    error::{Error, Result},
    process::Runner,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::Manager;
use tokio_util::sync::CancellationToken;

pub fn root() -> PathBuf {
    PathBuf::from(
        std::env::var_os("DSH_NATIVE_SMOKE_ROOT")
            .expect("native-smoke requires an isolated test root"),
    )
}
pub fn runner(resources: &Path) -> Runner {
    let provider = if let Some((_, provider)) =
        sandbox_controller::tools::bundled(resources, &root().join("tools"))
            .expect("verified packaged helper")
    {
        provider
    } else if let Some(archive) =
        std::env::var_os("DSH_TEST_TOOLS_ARCHIVE").filter(|v| !v.is_empty())
    {
        let archive = PathBuf::from(archive);
        let checksum = sandbox_controller::manifest::file_checksum(&archive)
            .expect("test tools archive")
            .1;
        sandbox_controller::tools::install(&archive, &checksum, &root().join("tools"))
            .expect("verified test tools")
            .1
    } else {
        PathBuf::from(std::env::var_os("DSH_TEST_PROVIDER").expect("DSH_TEST_PROVIDER"))
    };
    Runner {
        podman: PathBuf::from(std::env::var_os("DSH_TEST_PODMAN").expect("DSH_TEST_PODMAN")),
        provider,
        connection: std::env::var("DSH_TEST_CONNECTION")
            .ok()
            .filter(|value| !value.is_empty()),
        cancel: CancellationToken::new(),
    }
}
pub fn second_instance() {
    let _ = sandbox_controller::storage::atomic(&root().join("second-instance.json"), b"true");
}
pub fn report(candidate: &tauri::Url, allowed: bool) {
    if candidate.host_str() == Some("desktop-denial.invalid") {
        let _ = sandbox_controller::storage::atomic(
            &root().join("navigation.json"),
            if allowed { b"false" } else { b"true" },
        );
    }
    let Some(fragment) = candidate
        .fragment()
        .filter(|f| f.starts_with("__desktop_native_smoke="))
    else {
        return;
    };
    let decoded = tauri::Url::parse(&format!("https://smoke.invalid/?{fragment}"));
    if let Ok(url) = decoded
        && let Some((_, value)) = url.query_pairs().next()
    {
        let _ = sandbox_controller::storage::atomic(&root().join("ipc.json"), value.as_bytes());
    }
}
pub const SCRIPT: &str = r#"
window.addEventListener('load', async () => {
  const bridge = typeof window.__TAURI_INTERNALS__?.invoke === 'function';
  const commands = ['status','start','stop','restart','cancel','check_updates','set_background','native_update','set_network_policy','get_network_policy','take_logs','get_data_mount','set_data_mount'];
  const results = [];
  for (const command of commands) {
    const args = command === 'set_data_mount' ? {input:{path:null}} : {enabled:false};
    try { await window.__TAURI_INTERNALS__.invoke(command, args); results.push({command,denied:false}); }
    catch(error) { results.push({command,denied:bridge && String(error).includes('not allowed') || bridge && String(error).includes('permissions')}); }
  }
  const deadline = performance.now()+15000;
  while (document.body.innerText.length < 100 && performance.now()<deadline) await new Promise(requestAnimationFrame);
  location.hash = '__desktop_native_smoke='+encodeURIComponent(JSON.stringify({bridge,results,rendered:document.body.innerText.length>=100}));
  setTimeout(() => {location.href='https://desktop-denial.invalid/';}, 100);
});
"#;
pub fn run(app: tauri::AppHandle, state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let result: Result<()> = async {
            let mut controller = state.controller.lock().await;
            let url = controller.start().await?;
            snapshot(&state, &controller.status);
            product(&app, &url, controller.port.expect("ready port"))?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !(root().join("ipc.json").exists()
                && root().join("navigation.json").exists()
                && root().join("second-instance.json").exists())
                && std::time::Instant::now() < deadline
            {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            if !(root().join("ipc.json").exists()
                && root().join("navigation.json").exists()
                && root().join("second-instance.json").exists())
            {
                return Err(Error::new(
                    "native_smoke",
                    "The product WebView did not report native permission results.",
                ));
            }
            controller.background(true)?;
            snapshot(&state, &controller.status);
            drop(controller);
            let window = app
                .get_webview_window("product")
                .ok_or_else(|| Error::new("native_smoke", "Product window disappeared"))?;
            window.close().map_err(|_| {
                Error::new("native_smoke", "Cannot request background window close")
            })?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while window.is_visible().unwrap_or(true) && std::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            if window.is_visible().unwrap_or(true) {
                return Err(Error::new(
                    "native_smoke",
                    "Background window close did not hide the window",
                ));
            }
            let mut controller = state.controller.lock().await;
            controller.current_url().await?;
            sandbox_controller::storage::atomic(&root().join("background.json"), b"true")?;
            controller.background(false)?;
            snapshot(&state, &controller.status);
            drop(controller);
            window
                .close()
                .map_err(|_| Error::new("native_smoke", "Cannot request shutdown window close"))?;
            // A ready-window close only hides to the tray; the smoke run has
            // no tray to quit from, so it performs the explicit shutdown:
            // stop the owned sandbox and exit with the process.
            crate::shutdown(&app);
            Ok(())
        }
        .await;
        if let Err(error) = result {
            let _ = sandbox_controller::storage::atomic(
                &root().join("failure.json"),
                &serde_json::to_vec(&error).expect("error encoding"),
            );
            app.exit(0);
        }
    });
}
