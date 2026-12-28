#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(all(feature = "native-smoke", not(debug_assertions)))]
compile_error!("native-smoke requires debug assertions and cannot enter optimized installers");
#[cfg(feature = "native-smoke")]
mod smoke;
use sandbox_controller::{
    auth,
    compose::{AllowedEndpoint, NetworkPolicy},
    error::{Error, Result},
    lifecycle::{self, Controller, Phase, RecoveryKind, Status},
    runtime::{self, Delivery},
    storage::Store,
    updates::UpdateConfig,
};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_updater::UpdaterExt;
use tokio_util::sync::CancellationToken;

/// Bounded log scrollback so a long-running session cannot grow memory.
#[derive(Default)]
struct LogStore(Mutex<Vec<lifecycle::LogLine>>);
const LOG_HISTORY_LIMIT: usize = 2000;
impl LogStore {
    fn push(&self, lines: &[lifecycle::LogLine]) {
        let mut history = self.0.lock().expect("log lock");
        if history.len() + lines.len() > LOG_HISTORY_LIMIT {
            let overflow = (history.len() + lines.len() - LOG_HISTORY_LIMIT).min(history.len());
            history.drain(0..overflow);
        }
        history.extend_from_slice(lines);
    }
    fn take(&self) -> Vec<lifecycle::LogLine> {
        self.0.lock().expect("log lock").drain(..).collect()
    }
}
struct AppState {
    controller: tokio::sync::Mutex<Controller>,
    snapshot: Mutex<Status>,
    cancellation: Mutex<CancellationToken>,
    logs: Arc<LogStore>,
}
fn local(window: &WebviewWindow) -> Result<()> {
    let url = window
        .url()
        .map_err(|_| Error::new("permission", "Cannot establish the command origin."))?;
    let bundled = url.scheme() == "tauri" && url.host_str() == Some("localhost")
        || url.scheme() == "http" && url.host_str() == Some("tauri.localhost");
    let development = cfg!(debug_assertions)
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(1420);
    if window.label() != "setup" || !(bundled || development) {
        return Err(Error::new(
            "permission",
            "This WebView has no native command permissions.",
        ));
    }
    Ok(())
}
fn snapshot(state: &AppState, status: &Status) {
    *state.snapshot.lock().expect("status lock") = status.clone();
}
/// Stops the owned sandbox and exits; the tray menu is the explicit exit.
fn shutdown(handle: &tauri::AppHandle) {
    let handle = handle.clone();
    let state = handle.state::<Arc<AppState>>().inner().clone();
    state.cancellation.lock().expect("cancel lock").cancel();
    tauri::async_runtime::spawn(async move {
        let mut controller = state.controller.lock().await;
        if controller.stop().await.is_ok() {
            handle.exit(0);
        } else {
            snapshot(&state, &controller.status);
            if let Some(setup) = handle.get_webview_window("setup") {
                let _ = setup.show();
            }
        }
    });
}
fn tray_menu(app: &tauri::App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem};
    let open = MenuItem::with_id(app, "tray-open", "Open DSH Desktop", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Quit", true, None::<&str>)?;
    Menu::with_items(app, &[&open, &quit])
}
#[tauri::command]
fn status(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<Status> {
    local(&window)?;
    Ok(state.snapshot.lock().expect("status lock").clone())
}
fn product(app: &tauri::AppHandle, url: &str, port: u16) -> Result<()> {
    if let Some(old) = app.get_webview_window("product") {
        old.destroy()
            .map_err(|_| Error::new("webview", "Cannot replace the product window."))?;
    }
    let url = url
        .parse()
        .map_err(|_| Error::new("webview", "Cannot open the authenticated UI."))?;
    let builder = WebviewWindowBuilder::new(app, "product", WebviewUrl::External(url))
        .title("DSH Desktop")
        .inner_size(1200.0, 800.0)
        .on_navigation(move |candidate| {
            let allowed = auth::same_origin(candidate, port);
            #[cfg(feature = "native-smoke")]
            smoke::report(candidate, allowed);
            allowed
        })
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .disable_drag_drop_handler();
    #[cfg(feature = "native-smoke")]
    let builder = builder.initialization_script(smoke::SCRIPT);
    builder.build().map_err(|_| {
        Error::new(
            "webview",
            "Cannot create the sandbox WebView. Repair the operating system WebView runtime.",
        )
    })?;
    if let Some(setup) = app.get_webview_window("setup") {
        let _ = setup.hide();
    }
    Ok(())
}
async fn run_start(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    restart: bool,
) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    let mut pending = controller.status.clone();
    pending.phase = Phase::Provisioning;
    pending.failure = None;
    snapshot(&state, &pending);
    let cancellation = CancellationToken::new();
    controller.cancel = cancellation.clone();
    *state.cancellation.lock().expect("cancel lock") = cancellation;
    let result = if restart {
        controller.restart().await
    } else {
        controller.start().await
    };
    snapshot(&state, &controller.status);
    let url = result?;
    product(
        window.app_handle(),
        &url,
        controller.port.expect("ready port"),
    )
}
#[tauri::command]
async fn start(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    run_start(window, state, false).await
}
#[tauri::command]
async fn restart(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    run_start(window, state, true).await
}
/// One-click first-run remediation for the setup window. The kind is a
/// validated enum; every branch re-enters an existing setup path.
#[tauri::command]
async fn recover_runtime(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    kind: RecoveryKind,
) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    let result = controller.recover(kind).await;
    snapshot(&state, &controller.status);
    result
}
#[tauri::command]
async fn stop(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    let result = controller.stop().await;
    snapshot(&state, &controller.status);
    if result.is_ok() {
        if let Some(product) = window.app_handle().get_webview_window("product") {
            let _ = product.destroy();
        }
        let _ = window.show();
    }
    result
}
#[tauri::command]
fn cancel(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    local(&window)?;
    state.cancellation.lock().expect("cancel lock").cancel();
    Ok(())
}
#[tauri::command]
async fn check_updates(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    let result = controller.check_updates().await;
    *state.cancellation.lock().expect("cancel lock") = controller.cancel.clone();
    if let Err(error) = &result {
        controller.status.update = "failed".into();
        controller.status.failure = Some(error.clone());
    }
    snapshot(&state, &controller.status);
    result
}
/// Structured network-policy input; compose fragments or command text are never
/// accepted. All authoritative validation repeats natively in the controller.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NetworkPolicyInput {
    additional_blocks: Vec<String>,
    #[serde(default)]
    allowed_endpoints: Vec<AllowedEndpointInput>,
    #[serde(default)]
    cgnat_endpoints: Vec<AllowedEndpointInput>,
}
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AllowedEndpointInput {
    address: String,
    /// "TCP" or "UDP"; the controller parses it authoritatively.
    protocol: String,
    ports: Vec<u16>,
    #[serde(default)]
    label: Option<String>,
}
/// A legacy IP-only exception preserved as disabled pending user input.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingExceptionView {
    address: String,
    label: Option<String>,
    /// Public addresses need no exception at all: public egress is open.
    unnecessary: bool,
}
fn view_endpoints(list: &[AllowedEndpoint]) -> Vec<AllowedEndpointInput> {
    list.iter()
        .map(|endpoint| AllowedEndpointInput {
            address: endpoint.address.clone(),
            protocol: match endpoint.protocol {
                sandbox_controller::compose::Protocol::Tcp => "TCP".to_owned(),
                sandbox_controller::compose::Protocol::Udp => "UDP".to_owned(),
            },
            ports: endpoint.ports.clone(),
            label: endpoint.label.clone(),
        })
        .collect()
}
impl TryFrom<AllowedEndpointInput> for AllowedEndpoint {
    type Error = Error;
    fn try_from(endpoint: AllowedEndpointInput) -> Result<Self> {
        let protocol = match endpoint.protocol.trim().to_uppercase().as_str() {
            "TCP" => sandbox_controller::compose::Protocol::Tcp,
            "UDP" => sandbox_controller::compose::Protocol::Udp,
            _ => return Err(Error::invalid("The endpoint protocol must be TCP or UDP.")),
        };
        Ok(Self {
            address: endpoint.address,
            protocol,
            ports: endpoint.ports,
            label: endpoint.label,
        })
    }
}
impl TryFrom<NetworkPolicyInput> for NetworkPolicy {
    type Error = Error;
    fn try_from(input: NetworkPolicyInput) -> Result<Self> {
        Ok(Self {
            additional_blocks: input.additional_blocks,
            allowed_endpoints: input
                .allowed_endpoints
                .into_iter()
                .map(AllowedEndpoint::try_from)
                .collect::<Result<_>>()?,
            cgnat_endpoints: input
                .cgnat_endpoints
                .into_iter()
                .map(AllowedEndpoint::try_from)
                .collect::<Result<_>>()?,
        })
    }
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NetworkPolicyView {
    /// The protected baseline; the UI shows it read-only and never edits it.
    protected: Vec<String>,
    additional_blocks: Vec<String>,
    allowed_endpoints: Vec<AllowedEndpointInput>,
    /// The bounded shared carrier-NAT (Tailscale) endpoint exceptions.
    cgnat_endpoints: Vec<AllowedEndpointInput>,
    /// Legacy IP-only entries kept disabled until the user chooses protocol
    /// and ports; public addresses are flagged unnecessary.
    pending_exceptions: Vec<PendingExceptionView>,
    /// True once legacy IP-only settings were migrated at this startup.
    migrated_from_ip_only: bool,
}
#[tauri::command]
async fn get_network_policy(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
) -> Result<NetworkPolicyView> {
    local(&window)?;
    let controller = state.controller.lock().await;
    let policy = &controller.settings.network_policy;
    Ok(NetworkPolicyView {
        protected: NetworkPolicy::protected_baseline(),
        additional_blocks: policy.additional_blocks.clone(),
        allowed_endpoints: view_endpoints(&policy.allowed_endpoints),
        cgnat_endpoints: view_endpoints(&policy.cgnat_endpoints),
        pending_exceptions: controller
            .settings
            .pending_exceptions
            .iter()
            .map(|entry| PendingExceptionView {
                address: entry.address.clone(),
                label: entry.label.clone(),
                unnecessary: entry.unnecessary,
            })
            .collect(),
        migrated_from_ip_only: controller.settings.migrated_from_ip_only,
    })
}
#[tauri::command]
async fn set_network_policy(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    policy: NetworkPolicyInput,
) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    controller.set_network_policy(NetworkPolicy::try_from(policy)?)?;
    snapshot(&state, &controller.status);
    Ok(())
}
#[tauri::command]
async fn set_background(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    controller.background(enabled)?;
    snapshot(&state, &controller.status);
    Ok(())
}
/// The redacted log lines collected since the interface last asked.
#[tauri::command]
fn take_logs(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<lifecycle::LogLine>> {
    local(&window)?;
    Ok(state.logs.take())
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DataMountInput {
    /// `null` or empty removes the mapping and restores the session volume.
    path: Option<String>,
    /// A named mapping under /mnt; absent means the existing /data mapping.
    name: Option<String>,
}
#[derive(serde::Serialize)]
struct DataMountState {
    path: Option<String>,
    applied_path: Option<String>,
    supported: bool,
    named_mounts: Vec<sandbox_controller::compose::NamedMount>,
    applied_named_mounts: Vec<sandbox_controller::compose::NamedMount>,
}
#[tauri::command]
async fn set_data_mount(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    input: DataMountInput,
) -> Result<()> {
    local(&window)?;
    let mut controller = state.controller.lock().await;
    if let Some(name) = input.name.as_deref() {
        controller.set_named_mount(name, input.path.as_deref())?;
    } else {
        controller.set_data_mount(input.path.as_deref())?;
    }
    snapshot(&state, &controller.status);
    Ok(())
}
/// Reports the configured host folder and whether this runtime can share it.
#[tauri::command]
async fn get_data_mount(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
) -> Result<DataMountState> {
    local(&window)?;
    let controller = state.controller.lock().await;
    Ok(DataMountState {
        path: controller.settings.data_mount.clone(),
        applied_path: controller.settings.applied_data_mount.clone(),
        supported: runtime::host_folder_sharing_supported(),
        named_mounts: controller.settings.named_mounts.clone(),
        applied_named_mounts: controller.settings.applied_named_mounts.clone(),
    })
}
#[tauri::command]
async fn native_update(window: WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<()> {
    local(&window)?;
    let updater = window.app_handle().updater().map_err(|_| {
        Error::new(
            "native_update",
            "Native updates are not configured for this build.",
        )
    })?;
    let update = tokio::time::timeout(std::time::Duration::from_secs(30), updater.check())
        .await
        .map_err(|_| {
            Error::new(
                "native_update",
                "The desktop update check timed out. Retry when connected.",
            )
        })?
        .map_err(|_| {
            Error::new(
                "native_update",
                "Cannot check desktop updates. Retry when connected.",
            )
        })?;
    if let Some(update) = update {
        if update.download_url.scheme() != "https" {
            return Err(Error::new(
                "native_update",
                "The desktop update URL is insecure. This update was rejected; your sandbox is unchanged.",
            ));
        }
        let cancellation = state.cancellation.lock().expect("cancel lock").clone();
        let bytes = tokio::select! {
            bytes = tokio::time::timeout(std::time::Duration::from_secs(1800), update.download(|_,_|{},||{})) => bytes.map_err(|_|Error::new("native_update", "The desktop update download timed out. Your sandbox is still running; retry when connected."))?.map_err(|_|Error::new("native_update", "The desktop update download or signature check failed. Your sandbox is still running; retry when connected."))?,
            _ = cancellation.cancelled() => return Err(Error::new("cancelled", "Desktop update cancelled before installation.")),
        };
        let mut controller = state.controller.lock().await;
        controller.stop().await?;
        snapshot(&state, &controller.status);
        update.install(bytes).map_err(|_|Error::new("native_update", "The signed desktop update could not be installed. Your sessions are preserved; restart the sandbox or reopen the application to retry."))?;
        window.app_handle().restart();
    }
    Ok(())
}
fn main() {
    let context = tauri::generate_context!();
    #[cfg(feature = "native-smoke")]
    let context = {
        let mut context = context;
        let suffix = smoke::root()
            .file_name()
            .expect("test root name")
            .to_string_lossy()
            .to_ascii_lowercase();
        context.config_mut().identifier = format!("io.deepseek.sandbox.smoke.{suffix}");
        context
    };
    let app = tauri::Builder::default()
        .menu(|app| {
            let settings = tauri::menu::MenuItem::with_id(
                app,
                "sandbox-settings",
                "Sandbox settings",
                true,
                None::<&str>,
            )?;
            let submenu = tauri::menu::Submenu::with_items(app, "Sandbox", true, &[&settings])?;
            tauri::menu::Menu::with_items(app, &[&submenu])
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "sandbox-settings" | "tray-open" => {
                if let Some(window) = app.get_webview_window("setup") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "tray-quit" => shutdown(app),
            _ => {}
        })
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            #[cfg(feature = "native-smoke")]
            smoke::second_instance();
            let window = app
                .get_webview_window("product")
                .or_else(|| app.get_webview_window("setup"));
            if let Some(window) = window {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .on_tray_icon_event(|tray, event| {
            use tauri::tray::TrayIconEvent;
            if let TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("setup") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            status,
            start,
            stop,
            restart,
            cancel,
            check_updates,
            recover_runtime,
            set_background,
            native_update,
            get_network_policy,
            set_network_policy,
            take_logs,
            get_data_mount,
            set_data_mount
        ])
        .setup(|app| {
            let resource = app.path().resource_dir()?.join("resources");
            let resource = if cfg!(debug_assertions) && !resource.exists() {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources")
            } else {
                resource
            };
            let read = |name: &str| std::fs::read(resource.join(name));
            let delivery: Delivery = serde_json::from_slice(&read("runtime.json")?)?;
            let updates: UpdateConfig = serde_json::from_slice(&read("updates.json")?)?;
            #[cfg(not(feature = "native-smoke"))]
            let store = Store::open(app.path().app_data_dir()?, app.path().app_cache_dir()?)?;
            #[cfg(feature = "native-smoke")]
            let store = Store::open(smoke::root().join("data"), smoke::root().join("cache"))?;
            let controller = Controller::new(
                store,
                resource.join("releases"),
                delivery,
                updates,
                cfg!(debug_assertions),
            )?;
            #[cfg(feature = "native-smoke")]
            let controller = {
                let mut controller = controller;
                controller.runner = Some(smoke::runner(&resource));
                controller
            };
            let state = Arc::new(AppState {
                snapshot: Mutex::new(controller.status.clone()),
                cancellation: Mutex::new(CancellationToken::new()),
                controller: tokio::sync::Mutex::new(controller),
                logs: Arc::new(LogStore::default()),
            });
            let weak = Arc::downgrade(&state);
            let logs = state.logs.clone();
            {
                let mut controller = state.controller.try_lock().expect("new controller lock");
                controller.observer = Some(Arc::new(move |status| {
                    if let Some(state) = weak.upgrade() {
                        snapshot(&state, status);
                    }
                }));
                controller.log_observer = Some(Arc::new(move |lines| {
                    logs.push(lines);
                }));
            }
            app.manage(state.clone());
            // The status-bar tray is how the user reopens the window and
            // exits while the sandbox keeps running.
            let icon = app.handle().default_window_icon().cloned().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "The application icon is missing; the tray cannot be created.",
                )
            })?;
            let tray = tauri::tray::TrayIconBuilder::new()
                .icon(icon)
                .menu(&tray_menu(app)?)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray-open" => {
                        if let Some(window) = app.get_webview_window("setup") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "tray-quit" => shutdown(app),
                    _ => {}
                })
                .build(app)?;
            let _ = tray;
            #[cfg(feature = "native-smoke")]
            smoke::run(app.handle().clone(), state.clone());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut next_check = std::time::Instant::now();
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    let Ok(mut controller) = state.controller.try_lock() else {
                        continue;
                    };
                    if controller.status.phase == Phase::Ready {
                        // Best-effort: poll_logs delivers redacted lines to the log observer.
                        let _ = controller.poll_logs().await;
                        if controller.current_url().await.is_err() {
                            controller.status.phase = Phase::Failed;
                            controller.status.failure = Some(Error::new(
                                "container_stopped",
                                "The sandbox connection was lost. Restart to recover your session.",
                            ));
                            if let Some(product) = handle.get_webview_window("product") {
                                let _ = product.destroy();
                            }
                            if let Some(setup) = handle.get_webview_window("setup") {
                                let _ = setup.show();
                            }
                        } else if std::time::Instant::now() >= next_check {
                            if let Err(error) = controller.check_updates().await {
                                controller.status.update = "failed".into();
                                controller.status.failure = Some(error);
                            }
                            let jitter = u64::from(controller.settings.owner.as_bytes()[0]) % 300;
                            next_check = std::time::Instant::now()
                                + std::time::Duration::from_secs(
                                    controller.settings.update_hours * 3600 + jitter,
                                );
                        }
                    }
                    snapshot(&state, &controller.status);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let handle = window.app_handle().clone();
                let label = window.label().to_owned();
                let state = handle.state::<Arc<AppState>>().inner().clone();
                let keep_running = {
                    let status = state.snapshot.lock().expect("status lock");
                    status.phase == Phase::Ready
                };
                if !keep_running {
                    state.cancellation.lock().expect("cancel lock").cancel();
                }
                tauri::async_runtime::spawn(async move {
                    let mut controller = state.controller.lock().await;
                    if label == "product" && controller.status.phase != Phase::Ready {
                        return;
                    }
                    // A ready sandbox minimizes to the status bar instead of
                    // stopping; the tray menu is the explicit exit. The smoke
                    // run has no tray to quit from, so it drives the same
                    // shutdown explicitly (see the smoke module).
                    if controller.status.phase == Phase::Ready {
                        if let Some(window) = handle.get_webview_window(&label) {
                            let _ = window.hide();
                        }
                        return;
                    }
                    if controller.stop().await.is_ok() {
                        handle.exit(0);
                    } else {
                        snapshot(&state, &controller.status);
                        if let Some(setup) = handle.get_webview_window("setup") {
                            let _ = setup.show();
                        }
                    }
                });
            }
        })
        .build(context)
        .expect("Cannot initialize the desktop application");
    app.run(|handle, event| {
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
            shutdown(handle);
        }
    });
}
