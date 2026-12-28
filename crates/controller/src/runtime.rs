use crate::{
    error::{Error, Result},
    manifest::file_checksum,
    process::{Runner, execute},
    storage::Store,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub url: String,
    pub sha256: String,
    pub filename: String,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub tools: Option<Artifact>,
    pub podman: Option<Artifact>,
    pub provider: Option<Artifact>,
    pub machine: Option<Artifact>,
}
/// Podman machine names are limited to 30 characters, so the owner identifier
/// is hashed to a fixed-length suffix. The full owner stays in the ownership record.
pub fn machine_name(owner: &str) -> String {
    let digest = crate::manifest::hash(owner.as_bytes());
    format!("dsh-desktop-{}", &digest[..18])
}
fn shared_machine_name(owner: &str) -> String {
    machine_name(&format!("{owner}:host-home"))
}
pub const fn host_folder_sharing_supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos", windows))
}
#[cfg(target_os = "macos")]
fn host_home() -> Result<PathBuf> {
    let path = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
        Error::new(
            "data_mount_path",
            "The current user's home directory could not be determined.",
        )
    })?;
    let path = std::fs::canonicalize(path).map_err(|_| {
        Error::new(
            "data_mount_path",
            "The current user's home directory could not be accessed.",
        )
    })?;
    if path.to_string_lossy().contains(':') {
        return Err(Error::new(
            "data_mount_path",
            "The current user's home directory cannot be represented safely in a Podman mount.",
        ));
    }
    Ok(path)
}
fn configure_machine_share(init: &mut Command, shared_home: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    if shared_home {
        let home = host_home()?;
        init.args(["--volume"])
            .arg(format!("{}:{}:rw", home.display(), home.display()));
        return Ok(());
    }
    let _ = shared_home;
    init.args(["--volume", ""]);
    Ok(())
}
pub fn windows_guest_path(path: &str) -> Result<String> {
    let normalized = path.replace('\\', "/");
    let normalized = normalized.strip_prefix("//?/").unwrap_or(&normalized);
    let bytes = normalized.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'/' {
        return Err(Error::new(
            "data_mount_path",
            "Choose a local Windows drive folder; network paths are not supported.",
        ));
    }
    let drive = (bytes[0] as char).to_ascii_lowercase();
    let mut components = Vec::new();
    for component in normalized[3..].split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(Error::new(
                "data_mount_path",
                "The Windows folder path is not in a supported canonical form.",
            ));
        }
        components.push(component);
    }
    if components.is_empty() {
        return Err(Error::new(
            "data_mount_path",
            "A drive root cannot be mapped into the sandbox.",
        ));
    }
    Ok(format!("/mnt/{drive}/{}", components.join("/")))
}
/// Resolve the host path to the corresponding path visible to Podman in its VM.
pub fn container_data_mount_path(path: &Path) -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        let home = host_home()?;
        if !path.starts_with(&home) || path == home {
            return Err(Error::new(
                "data_mount_path",
                "On macOS, choose a folder inside your home directory. The home directory itself cannot be mapped.",
            ));
        }
    }
    #[cfg(windows)]
    {
        windows_guest_path(path.to_str().ok_or_else(|| {
            Error::new(
                "data_mount_path",
                "The Windows folder path cannot be represented safely.",
            )
        })?)
    }
    #[cfg(not(windows))]
    {
        let path = path
            .to_str()
            .ok_or_else(|| Error::new("data_mount_path", "The folder path is not valid UTF-8."))?;
        Ok(path.to_owned())
    }
}
fn desired_shared_home(owner: &str, requested: bool) -> bool {
    cfg!(target_os = "macos") && requested && shared_machine_name(owner) != machine_name(owner)
}
fn machine_name_for_sharing(owner: &str, shared_home: bool) -> String {
    if shared_home {
        shared_machine_name(owner)
    } else {
        machine_name(owner)
    }
}
fn read_machine_record(store: &Store) -> Result<Option<serde_json::Value>> {
    let path = store.data.join("machine.json");
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(Error::io)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| Error::new("ownership", "The app machine ownership record is invalid."))
}
fn managed_machine_names(record: &serde_json::Value, owner: &str) -> Result<Vec<String>> {
    let mut names = record["machines"]
        .as_array()
        .map(|names| {
            names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(active) = record["name"].as_str()
        && !names.iter().any(|name| name == active)
    {
        names.push(active.to_owned());
    }
    let valid = [machine_name(owner), shared_machine_name(owner)];
    if names
        .iter()
        .any(|name| !valid.iter().any(|expected| expected == name))
    {
        return Err(Error::new(
            "ownership",
            "The app machine ownership record contains an unknown machine. Preserve it and repair setup.",
        ));
    }
    names.sort();
    names.dedup();
    Ok(names)
}
pub fn machine_shares_home(store: &Store) -> Result<bool> {
    Ok(read_machine_record(store)?
        .is_some_and(|record| record["shared_home"].as_bool() == Some(true)))
}
#[derive(Clone)]
pub struct MachineMigration {
    pub from: String,
    pub from_shared_home: bool,
    pub backup: String,
    pub bytes: u64,
    pub sha256: String,
}
pub fn pending_machine_migration(store: &Store) -> Result<Option<MachineMigration>> {
    let Some(record) = read_machine_record(store)? else {
        return Ok(None);
    };
    let Some(migration) = record.get("migration") else {
        return Ok(None);
    };
    let from = migration["from"].as_str().unwrap_or_default();
    let from_shared_home = migration["from_shared_home"].as_bool().unwrap_or(false);
    let backup = migration["backup"].as_str().unwrap_or_default();
    let bytes = migration["bytes"].as_u64().unwrap_or_default();
    let sha256 = migration["sha256"].as_str().unwrap_or_default();
    if backup != "machine-data-migration.tar"
        || from
            != machine_name_for_sharing(
                record["owner"].as_str().unwrap_or_default(),
                from_shared_home,
            )
        || from == record["name"].as_str().unwrap_or_default()
        || bytes == 0
        || !crate::manifest::digest(&format!("sha256:{sha256}"))
        || migration["to"].as_str() != record["name"].as_str()
    {
        return Err(Error::new(
            "machine_migration",
            "The machine migration record is invalid. Preserve the session backup before retrying.",
        ));
    }
    Ok(Some(MachineMigration {
        from: from.to_owned(),
        from_shared_home,
        backup: backup.to_owned(),
        bytes,
        sha256: sha256.to_owned(),
    }))
}
pub fn begin_machine_migration(
    store: &Store,
    owner: &str,
    shared_home: bool,
    backup: &str,
    bytes: u64,
    sha256: &str,
) -> Result<String> {
    let mut record = read_machine_record(store)?
        .ok_or_else(|| Error::new("ownership", "The app machine ownership record is missing."))?;
    if record["owner"] != owner
        || backup != "machine-data-migration.tar"
        || bytes == 0
        || !crate::manifest::digest(&format!("sha256:{sha256}"))
    {
        return Err(Error::new(
            "ownership",
            "Machine migration ownership or backup metadata is invalid.",
        ));
    }
    if record.get("migration").is_some() {
        return Err(Error::new(
            "machine_migration",
            "A previous machine migration must be recovered before starting another.",
        ));
    }
    let from = record["name"]
        .as_str()
        .ok_or_else(|| Error::new("ownership", "The active app machine is not recorded."))?
        .to_owned();
    let from_shared_home = record["shared_home"].as_bool() == Some(true);
    let to = machine_name_for_sharing(owner, shared_home);
    if from == to {
        return Err(Error::new(
            "machine_migration",
            "The app machine already has the requested host-folder configuration.",
        ));
    }
    let mut machines = managed_machine_names(&record, owner)?;
    if !machines.contains(&to) {
        machines.push(to.clone());
    }
    record["machines"] = serde_json::json!(machines);
    record["name"] = serde_json::json!(to);
    record["shared_home"] = serde_json::json!(shared_home);
    record["state"] = serde_json::json!("migration_pending");
    record["migration"] = serde_json::json!({
        "from": from,
        "from_shared_home": from_shared_home,
        "to": to,
        "backup": backup,
        "bytes": bytes,
        "sha256": sha256,
    });
    store.json("machine.json", &record)?;
    Ok(from)
}
pub fn rollback_machine_migration(store: &Store) -> Result<Option<MachineMigration>> {
    let Some(mut record) = read_machine_record(store)? else {
        return Ok(None);
    };
    let Some(migration) = pending_machine_migration(store)? else {
        return Ok(None);
    };
    record["name"] = serde_json::json!(migration.from);
    record["shared_home"] = serde_json::json!(migration.from_shared_home);
    record["state"] = serde_json::json!("ready");
    record
        .as_object_mut()
        .expect("machine record object")
        .remove("migration");
    store.json("machine.json", &record)?;
    Ok(Some(migration))
}
pub fn complete_machine_migration(store: &Store) -> Result<()> {
    let mut record = read_machine_record(store)?
        .ok_or_else(|| Error::new("ownership", "The app machine ownership record is missing."))?;
    if record.get("migration").is_none() {
        return Err(Error::new(
            "machine_migration",
            "There is no pending machine migration to complete.",
        ));
    }
    record["state"] = serde_json::json!("ready");
    record
        .as_object_mut()
        .expect("machine record object")
        .remove("migration");
    store.json("machine.json", &record)
}
pub async fn stop_machine(runner: &Runner, name: &str) -> Result<()> {
    let mut local = runner.clone();
    local.connection = None;
    local.podman(&["machine", "stop", name], 180).await?;
    Ok(())
}
fn find(name: &str, private: &Path) -> Option<PathBuf> {
    let executable = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let local = private.join(&executable);
    if local.is_file() {
        return Some(local);
    }
    let found = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|dir| dir.join(&executable))
        .find(|p| p.is_file());
    found.or_else(|| installation(name))
}
/// Launching from the GUI inherits only launchd's bare PATH, which omits the
/// common system Podman locations, so well-defined prefixes are checked after
/// PATH on macOS (Windows has its own single installation location).
fn installation(name: &str) -> Option<PathBuf> {
    let executable = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    if cfg!(target_os = "macos") {
        // The official installer installs under /opt/podman; Homebrew uses
        // /opt/homebrew on Apple Silicon and /usr/local on Intel.
        first_existing(
            &["/opt/podman/bin", "/opt/homebrew/bin", "/usr/local/bin"],
            &executable,
        )
    } else if cfg!(windows) && name == "podman" {
        windows_installation()
    } else {
        None
    }
}
/// The first existing executable among the candidate prefixes.
pub fn first_existing(prefixes: &[&str], executable: &str) -> Option<PathBuf> {
    prefixes
        .iter()
        .map(|prefix| Path::new(prefix).join(executable))
        .find(|path| path.is_file())
}
/// Download destinations and checksums are trusted build resources, never supplied by web content.
pub async fn download(
    artifact: &Artifact,
    directory: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let url = reqwest::Url::parse(&artifact.url)
        .map_err(|_| Error::invalid("Invalid runtime distribution URL."))?;
    if url.scheme() != "https"
        || artifact.filename.is_empty()
        || artifact.filename.len() > 120
        || !artifact
            .filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        || artifact.filename.starts_with('.')
        || !crate::manifest::digest(&format!("sha256:{}", artifact.sha256))
    {
        return Err(Error::invalid("Invalid runtime distribution metadata."));
    }
    let destination = directory.join(&artifact.filename);
    if destination.exists() && file_checksum(&destination)?.1 == artifact.sha256 {
        return Ok(destination);
    }
    std::fs::create_dir_all(directory).map_err(Error::io)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(1800))
        .build()
        .map_err(|_| Error::new("download", "Cannot initialize the runtime download."))?;
    let mut response = tokio::select! {
        r = client.get(url).send() => r.map_err(|_|Error::new("download", "Runtime download failed. Check the connection and retry."))?,
        _ = cancel.cancelled() => return Err(Error::new("cancelled", "Runtime download cancelled.")),
    };
    if !response.status().is_success() {
        return Err(Error::new(
            "download",
            "The runtime distribution is unavailable. Retry later.",
        ));
    }
    let max_bytes = 8 * 1024 * 1024 * 1024u64;
    let free = fs2::available_space(directory).map_err(Error::io)?;
    if response
        .content_length()
        .is_some_and(|n| n > max_bytes || n.saturating_add(256 * 1024 * 1024) > free)
    {
        return Err(Error::new(
            "disk_space",
            "The runtime download exceeds the available disk space or size limit.",
        ));
    }
    let temporary = tempfile::NamedTempFile::new_in(directory).map_err(Error::io)?;
    let mut writer = tokio::fs::File::from_std(temporary.reopen().map_err(Error::io)?);
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    loop {
        let chunk = tokio::select! {
            chunk=response.chunk()=>chunk.map_err(|_|Error::new("download", "The runtime download was interrupted. Retry when connected."))?,
            _=cancel.cancelled()=>return Err(Error::new("cancelled", "Runtime download cancelled.")),
        };
        let Some(chunk) = chunk else { break };
        total = total.saturating_add(chunk.len() as u64);
        if total > max_bytes || total.saturating_add(256 * 1024 * 1024) > free {
            return Err(Error::new(
                "disk_space",
                "The runtime download exceeded the available space or size limit.",
            ));
        }
        hasher.update(&chunk);
        writer.write_all(&chunk).await.map_err(Error::io)?;
    }
    writer.sync_all().await.map_err(Error::io)?;
    drop(writer);
    if crate::manifest::hex(&hasher.finalize()) != artifact.sha256 {
        return Err(Error::new(
            "runtime_signature",
            "The runtime checksum does not match trusted metadata. The download was rejected.",
        ));
    }
    temporary
        .persist(&destination)
        .map_err(|e| Error::io(e.error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o700))
            .map_err(Error::io)?;
    }
    Ok(destination)
}

pub async fn discover(
    store: &Store,
    resources: &Path,
    owner: &str,
    delivery: &Delivery,
    cancel: CancellationToken,
) -> Result<Runner> {
    let private = store.data.join("tools");
    let bundled = if let Some(artifact) = &delivery.tools {
        if private.join(&artifact.sha256).exists() {
            Some(crate::tools::installed(&artifact.sha256, &private)?)
        } else {
            let archive = download(artifact, &store.cache.join("runtime"), &cancel).await?;
            Some(crate::tools::install(&archive, &artifact.sha256, &private)?)
        }
    } else {
        crate::tools::bundled(resources, &private)?
    };
    let podman = match find("podman", &private) {
        Some(path) if compatible(&path, &cancel).await? => path,
        _ if bundled.as_ref().is_some_and(|b| b.0.is_some()) => bundled
            .as_ref()
            .and_then(|b| b.0.clone())
            .expect("bundled Podman"),
        None => {
            let artifact = delivery.podman.as_ref().ok_or_else(||Error::new("setup_required", "Podman is missing. Install the supported Podman distribution, then retry setup."))?;
            let downloaded = download(artifact, &private, &cancel).await?;
            if artifact.filename.ends_with(".pkg") {
                let mut open = Command::new("/usr/bin/open");
                open.arg(&downloaded);
                execute(open, 30, &cancel).await?;
                return Err(Error::new(
                    "authorization_required",
                    "Complete the Podman installer authorization, then retry. Your setup state has been preserved.",
                ));
            }
            if cfg!(windows) && artifact.filename.ends_with(".msi") {
                let mut installer = Command::new("powershell.exe");
                installer.args(["-NoProfile", "-NonInteractive", "-Command"]);
                let file = downloaded.to_string_lossy().replace('\'', "''");
                installer.arg(format!("$p=Start-Process msiexec.exe -ArgumentList @('/i','\"{file}\"','/passive','/norestart') -Wait -PassThru; if($p.ExitCode -eq 3010){{'reboot'}} elseif($p.ExitCode -ne 0){{exit 1}}"));
                let result = execute(installer, 600, &cancel).await?;
                if String::from_utf8_lossy(&result).trim() != "reboot"
                    && windows_installation().is_some()
                {
                    return Box::pin(discover(store, resources, owner, delivery, cancel)).await;
                }
                return Err(Error::new(
                    "reboot_required",
                    "Complete Windows runtime and WSL setup, restart if requested, then retry.",
                ));
            }
            if artifact.filename.ends_with(".deb") || artifact.filename.ends_with(".rpm") {
                if !cfg!(target_os = "linux") {
                    return Err(Error::invalid(
                        "Linux runtime packages cannot be installed on this operating system.",
                    ));
                }
                let mut installer = Command::new("pkexec");
                if artifact.filename.ends_with(".deb") {
                    installer.args([
                        "/usr/bin/apt-get",
                        "install",
                        "--yes",
                        "--no-install-recommends",
                    ]);
                } else {
                    installer.args(["/usr/bin/dnf", "install", "--assumeyes"]);
                }
                installer.arg(&downloaded);
                execute(installer, 600, &cancel).await.map_err(|error| if error.code == "cancelled" {error} else {Error::new("authorization_required", "Authorize the verified Podman package installation through the operating system, then retry. Existing workloads were preserved.")})?;
                return Box::pin(discover(store, resources, owner, delivery, cancel)).await;
            }
            if artifact.filename
                != if cfg!(windows) {
                    "podman.exe"
                } else {
                    "podman"
                }
            {
                return Err(Error::new(
                    "setup_required",
                    "Install the verified runtime distribution with the operating system package manager, then retry.",
                ));
            }
            downloaded
        }
        Some(_) => {
            return Err(Error::new(
                "runtime_version",
                "The installed Podman is incompatible. Configure a verified private runtime bundle and retry; the existing installation was preserved.",
            ));
        }
    };
    let provider = match bundled {
        Some((_, provider)) => provider,
        None => resolve_provider(&private, delivery, &cancel).await?,
    };
    let runner = Runner {
        podman,
        provider,
        connection: None,
        cancel: cancel.clone(),
    };
    let mut version_command = runner.command();
    version_command.arg("--version");
    let version = execute(version_command, 30, &cancel).await?;
    validate_version(
        String::from_utf8_lossy(&version)
            .trim()
            .strip_prefix("podman version ")
            .unwrap_or_default(),
    )?;
    if !compatible_provider(&runner.provider, &cancel).await? {
        return Err(Error::new(
            "provider_version",
            "Install the supported podman-compose 1.6.0 helper, then retry.",
        ));
    }
    if cfg!(target_os = "linux") {
        let info = runner.json(&["info", "--format", "json"]).await?;
        validate_version(info["version"]["Version"].as_str().unwrap_or_default())?;
        if info["host"]["serviceIsRemote"] != false {
            return Err(Error::new(
                "local_runtime_required",
                "Configure a local rootless Podman runtime for the desktop. Your remote connections were preserved.",
            ));
        }
        if info["host"]["security"]["rootless"] != true {
            return Err(Error::new(
                "rootless_required",
                "Configure a rootless Podman installation before starting the sandbox.",
            ));
        }
        return Ok(runner);
    }
    #[cfg(windows)]
    windows_prerequisites(&cancel).await?;
    #[cfg(target_os = "macos")]
    {
        let mut virtualization = Command::new("/usr/sbin/sysctl");
        virtualization.args(["-n", "kern.hv_support"]);
        if String::from_utf8_lossy(&execute(virtualization, 30, &cancel).await?).trim() != "1" {
            return Err(Error::new(
                "virtualization_required",
                "This Mac does not provide the hardware virtualization required by Podman.",
            ));
        }
    }
    let settings = store.settings()?;
    let initial_shared_home = desired_shared_home(
        owner,
        settings.data_mount.is_some() || !settings.named_mounts.is_empty(),
    );
    let recorded = read_machine_record(store)?;
    if recorded
        .as_ref()
        .is_some_and(|record| record["owner"] != owner)
    {
        return Err(Error::new(
            "ownership",
            "The app machine ownership record does not match this installation. Preserve it and repair setup.",
        ));
    }
    let shared_home = recorded
        .as_ref()
        .is_some_and(|record| record["shared_home"].as_bool() == Some(true))
        || (recorded.is_none() && initial_shared_home);
    let machine = recorded
        .as_ref()
        .and_then(|record| record["name"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| machine_name_for_sharing(owner, shared_home));
    if machine != machine_name_for_sharing(owner, shared_home) {
        return Err(Error::new(
            "ownership",
            "The app machine record has an inconsistent host-folder configuration. Preserve it and repair setup.",
        ));
    }
    let mut managed = if let Some(record) = &recorded {
        managed_machine_names(record, owner)?
    } else {
        vec![machine.clone()]
    };
    if !managed.contains(&machine) {
        managed.push(machine.clone());
    }
    let mut list = runner.command();
    list.args(["machine", "list", "--format", "json"]);
    let machines: serde_json::Value = serde_json::from_slice(&execute(list, 30, &cancel).await?)
        .map_err(|_| Error::new("machine", "Cannot inspect Podman machines."))?;
    if recorded.is_none()
        && [machine_name(owner), shared_machine_name(owner)]
            .iter()
            .any(|name| {
                machines.as_array().is_some_and(|entries| {
                    entries
                        .iter()
                        .any(|entry| entry["Name"].as_str() == Some(name.as_str()))
                })
            })
    {
        return Err(Error::new(
            "ownership",
            "An app machine exists without an ownership record. Preserve it and repair setup.",
        ));
    }
    let existing = machines
        .as_array()
        .and_then(|a| a.iter().find(|m| m["Name"] == machine));
    if existing.is_some() && recorded.is_none() {
        return Err(Error::new(
            "ownership",
            "A machine with this name exists without an app ownership record. Preserve it and repair setup.",
        ));
    }
    let machine_entries = machines
        .as_array()
        .ok_or_else(|| Error::new("machine", "Cannot inspect Podman machines."))?;
    for sibling in managed.iter().filter(|name| **name != machine) {
        if machine_entries.iter().any(|entry| {
            entry["Name"].as_str() == Some(sibling.as_str()) && entry["Running"] == true
        }) {
            let sibling_runner = Runner {
                connection: Some(sibling.clone()),
                ..runner.clone()
            };
            ensure_no_foreign_running_containers(&sibling_runner, owner).await?;
            let mut stop = runner.command();
            stop.args(["machine", "stop", sibling]);
            execute(stop, 180, &cancel)
                .await
                .map_err(connection_blocked)?;
        }
    }
    if existing.is_none() {
        let artifact = delivery.machine.as_ref().ok_or_else(||Error::new("machine_image", "The verified machine image is missing. Configure runtime delivery or repair the installation."))?;
        let image = download(artifact, &store.cache.join("runtime"), &cancel).await?;
        let mut record = recorded.unwrap_or_else(
            || serde_json::json!({"name":machine,"owner":owner,"machines":managed}),
        );
        record["name"] = serde_json::json!(machine);
        record["owner"] = serde_json::json!(owner);
        record["shared_home"] = serde_json::json!(shared_home);
        record["machines"] = serde_json::json!(managed);
        record["state"] = serde_json::json!("creating");
        store.json("machine.json", &record)?;
        let mut init = runner.command();
        init.args([
            "machine",
            "init",
            "--update-connection=false",
            "--rootful=false",
            "--cpus",
            "4",
            "--memory",
            "6144",
            "--disk-size",
            "60",
        ]);
        configure_machine_share(&mut init, shared_home)?;
        init.arg("--image").arg(image).arg(&machine);
        execute(init, 600, &cancel).await?;
    }
    let mut inspect = runner.command();
    inspect.args(["machine", "inspect", &machine]);
    let inspected: serde_json::Value =
        serde_json::from_slice(&execute(inspect, 30, &cancel).await?)
            .map_err(|_| Error::new("machine", "Cannot inspect sandbox machine resources"))?;
    let resources = &inspected[0]["Resources"];
    if resources["CPUs"].as_u64().unwrap_or_default() < 4
        || resources["Memory"].as_u64().unwrap_or_default() < 6144
        || resources["DiskSize"].as_u64().unwrap_or_default() < 60
    {
        return Err(Error::new(
            "machine_resources",
            "The sandbox machine needs at least 4 CPUs, 6 GiB of memory and 60 GiB of disk. Increase its resources, then retry.",
        ));
    }
    if existing.is_none_or(|m| m["Running"] != true) {
        let mut start = runner.command();
        start.args(["machine", "start", "--update-connection=false", &machine]);
        execute(start, 180, &cancel)
            .await
            .map_err(connection_blocked)?;
    }
    let mut record = read_machine_record(store)?
        .unwrap_or_else(|| serde_json::json!({"name":machine,"owner":owner,"machines":managed}));
    record["name"] = serde_json::json!(machine);
    record["owner"] = serde_json::json!(owner);
    record["shared_home"] = serde_json::json!(shared_home);
    record["machines"] = serde_json::json!(managed);
    if record.get("migration").is_none() {
        record["state"] = serde_json::json!("ready");
    }
    store.json("machine.json", &record)?;
    let runner = Runner {
        connection: Some(machine),
        ..runner
    };
    let info = runner
        .json(&["info", "--format", "json"])
        .await
        .map_err(connection_blocked)?;
    validate_version(info["version"]["Version"].as_str().unwrap_or_default())?;
    if info["host"]["security"]["rootless"] != true {
        return Err(Error::new(
            "rootless_required",
            "The app machine must use a rootless Podman connection.",
        ));
    }
    Ok(runner)
}
fn container_is_running(container: &serde_json::Value) -> Result<bool> {
    let state = container["State"]
        .as_str()
        .or_else(|| container["Status"].as_str())
        .ok_or_else(|| {
            Error::new(
                "runtime_response",
                "Cannot determine workload state before switching the app machine.",
            )
        })?
        .to_ascii_lowercase();
    if state == "running" || state.starts_with("up ") {
        return Ok(true);
    }
    if [
        "created",
        "configured",
        "exited",
        "paused",
        "removing",
        "stopped",
    ]
    .iter()
    .any(|known| {
        state == *known
            || state
                .strip_prefix(known)
                .is_some_and(|suffix| suffix.starts_with(' '))
    }) {
        return Ok(false);
    }
    Err(Error::new(
        "runtime_response",
        "Cannot determine workload state before switching the app machine.",
    ))
}
pub async fn ensure_no_foreign_running_containers(runner: &Runner, owner: &str) -> Result<()> {
    let containers = runner.json(&["ps", "--all", "--format", "json"]).await?;
    let containers = containers.as_array().ok_or_else(|| {
        Error::new(
            "runtime_response",
            "Cannot verify workloads before switching the app machine.",
        )
    })?;
    for container in containers {
        if !container_is_running(container)? {
            continue;
        }
        let id = container["Id"]
            .as_str()
            .or_else(|| container["ID"].as_str())
            .ok_or_else(|| {
                Error::new(
                    "runtime_response",
                    "Cannot identify a running workload before switching the app machine.",
                )
            })?;
        let details = runner.json(&["inspect", id]).await?;
        if details[0]["Config"]["Labels"][crate::compose::OWNER_LABEL] != owner {
            return Err(Error::new(
                "foreign_workload",
                "A non-desktop container is running in the app machine. Stop it manually before changing the host-folder mapping; its machine and data were left untouched.",
            ));
        }
    }
    Ok(())
}
/// On Apple Virtualization only one Podman VM can run at a time, so starting
/// or contacting the app machine while another occupies the slot is the
/// actionable connection failure; every other failure keeps its own code.
fn connection_blocked(error: Error) -> Error {
    if error.code == "runtime_command" || error.code == "timeout" {
        return Error::new(
            "connection_busy",
            "Another Podman machine is holding the only available virtual machine slot. Stop it from the setup window, or close it in Podman Desktop, then retry.",
        );
    }
    error
}
/// Names of machines a recovery stop may target: every *running* machine
/// except the app-owned one. Stopped machines are authorized solely by the
/// user's explicit recovery action, so the filter must be exact.
fn stop_targets<'a>(machines: &'a [serde_json::Value], owned: &'a str) -> Vec<&'a str> {
    machines
        .iter()
        .filter(|machine| machine["Name"].as_str().is_some_and(|n| n != owned))
        .filter(|machine| machine["Running"] == true)
        .filter_map(|machine| machine["Name"].as_str())
        .collect()
}
/// Stops every running Podman machine except the app-owned one. The app owns
/// only its own machine (`machine_name(owner)`, recorded with an ownership
/// entry). Each stop is bounded and independent: one stuck machine cannot
/// block the others, and the caller re-runs discovery.
pub async fn recover_connection(
    store: &Store,
    resources: &Path,
    owner: &str,
    cancel: CancellationToken,
) -> Result<()> {
    let private = store.data.join("tools");
    let bundled = crate::tools::bundled(resources, &private)?;
    let podman = match find("podman", &private) {
        Some(path) if compatible(&path, &cancel).await.unwrap_or(false) => Some(path),
        _ => bundled.and_then(|b| b.0),
    };
    let Some(podman) = podman.filter(|path| path.is_file()) else {
        return Err(Error::new(
            "setup_required",
            "Podman is missing. Install the supported Podman distribution, then retry setup.",
        ));
    };
    let mut list = Command::new(&podman);
    list.args(["machine", "list", "--format", "json"]);
    let machines: Vec<serde_json::Value> =
        serde_json::from_slice(&execute(list, 30, &cancel).await?)
            .map_err(|_| Error::new("machine", "Cannot inspect Podman machines."))?;
    let owned = machine_name(owner);
    for machine in machines {
        if cancel.is_cancelled() {
            return Err(Error::new(
                "cancelled",
                "Recovery cancelled before the machine stop completed.",
            ));
        }
        if let Some(name) = stop_targets(&[machine], &owned).first().copied() {
            let mut stop = Command::new(&podman);
            stop.args(["machine", "stop", name]);
            let _ = execute(stop, 120, &cancel).await;
        }
    }
    Ok(())
}
async fn compatible(path: &Path, cancel: &CancellationToken) -> Result<bool> {
    let mut command = Command::new(path);
    command.arg("--version");
    match execute(command, 30, cancel).await {
        Ok(bytes) => Ok(validate_version(
            String::from_utf8_lossy(&bytes)
                .trim()
                .strip_prefix("podman version ")
                .unwrap_or_default(),
        )
        .is_ok()),
        Err(error) if error.code == "cancelled" => Err(error),
        Err(_) => Ok(false),
    }
}
fn windows_installation() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .map(|p| p.join("RedHat/Podman/podman.exe"))
        .filter(|p| p.is_file())
}
async fn compatible_provider(path: &Path, cancel: &CancellationToken) -> Result<bool> {
    let mut command = Command::new(path);
    // The pretty version command invokes `podman` from PATH, which need not
    // exist when this installation uses a verified private runtime.
    command.args(["--dry-run", "version", "--format", "json"]);
    match execute(command, 30, cancel).await {
        Ok(bytes) => Ok(serde_json::from_slice::<serde_json::Value>(&bytes)
            .is_ok_and(|value| value["version"] == "1.6.0")),
        Err(error) if error.code == "cancelled" => Err(error),
        Err(_) => Ok(false),
    }
}
async fn resolve_provider(
    private: &Path,
    delivery: &Delivery,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if let Some(path) = find("podman-compose", private)
        && compatible_provider(&path, cancel).await?
    {
        return Ok(path);
    }
    // A helper the delivery cannot provide is unrecoverable from the setup
    // window; a helper that could be supplied but was not found is the
    // actionable one-click helper-install condition.
    let Some(artifact) = delivery.provider.as_ref() else {
        return Err(Error::new(
            "provider_missing",
            "The pinned compose helper is missing from the verified tools. Repair runtime tools, then retry.",
        ));
    };
    download(artifact, private, cancel).await?;
    if let Some(path) = find("podman-compose", private)
        && compatible_provider(&path, cancel).await.unwrap_or(false)
    {
        return Ok(path);
    }
    Err(Error::new(
        "provider_missing",
        "The pinned compose helper is missing from the verified tools. Repair runtime tools, then retry.",
    ))
}
#[cfg(windows)]
async fn windows_prerequisites(cancel: &CancellationToken) -> Result<()> {
    let mut virtualization = Command::new("powershell.exe");
    virtualization.args(["-NoProfile", "-NonInteractive", "-Command", "if((Get-CimInstance Win32_ComputerSystem).HypervisorPresent -or (Get-CimInstance Win32_Processor | Where-Object VirtualizationFirmwareEnabled)){'ready'}else{'firmware'}"]);
    if String::from_utf8_lossy(&execute(virtualization, 30, cancel).await?).trim() != "ready" {
        return Err(Error::new(
            "virtualization_required",
            "Enable hardware virtualization in the computer's firmware settings, restart Windows, then retry setup.",
        ));
    }
    let mut status = Command::new("wsl.exe");
    status.arg("--status");
    match execute(status, 30, cancel).await {
        Ok(_) => return Ok(()),
        Err(error) if error.code == "cancelled" => return Err(error),
        Err(_) => {}
    }
    let mut install = Command::new("powershell.exe");
    install.args(["-NoProfile", "-Command", "$p=Start-Process wsl.exe -ArgumentList @('--install','--no-distribution') -Verb RunAs -Wait -PassThru; if($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010){exit 1}"]);
    execute(install, 600, cancel).await.map_err(|_|Error::new("authorization_required", "Windows requires authorization to enable WSL2 and virtualization. Complete setup, then retry."))?;
    Err(Error::new(
        "reboot_required",
        "WSL2 setup was requested. Restart Windows if prompted and retry; your sandbox setup is preserved.",
    ))
}
pub fn validate_version(version: &str) -> Result<()> {
    let version = semver::Version::parse(version)
        .map_err(|_| Error::new("runtime_version", "Cannot determine the Podman version."))?;
    if version.major != 6 || version.minor != 1 {
        return Err(Error::new(
            "runtime_version",
            "This desktop supports Podman 6.1.x. Install a compatible runtime and retry.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod recovery {
    use super::*;
    #[test]
    fn machine_has_no_default_host_shares() {
        let mut init = Command::new("podman");
        configure_machine_share(&mut init, false).unwrap();
        let args: Vec<_> = init.as_std().get_args().collect();
        assert_eq!(args, ["--volume", ""]);
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn machine_shares_only_the_requested_home() {
        let mut init = Command::new("podman");
        configure_machine_share(&mut init, true).unwrap();
        let home = host_home().unwrap();
        let expected = format!("{}:{}:rw", home.display(), home.display());
        let args: Vec<_> = init.as_std().get_args().collect();
        assert_eq!(args, ["--volume", expected.as_str()]);
    }
    fn machine(name: &str, running: bool) -> serde_json::Value {
        serde_json::json!({"Name": name, "Running": running})
    }
    fn blocked(code: &'static str) -> bool {
        connection_blocked(Error::new(code, "original")).code == "connection_busy"
    }
    #[test]
    fn recovery_stops_only_running_foreign_machines() {
        let owned = machine_name("e631fe6740eb4a1abb4e9faf78c1c51c");
        let machines = vec![
            machine(owned.as_str(), true),           // the app's own machine
            machine("podman-machine-default", true), // a foreign running one
            machine("podman-machine-stopped", false),
            machine("other-busy", true),
        ];
        assert_eq!(
            stop_targets(&machines, &owned),
            vec!["podman-machine-default", "other-busy"]
        );
    }
    #[test]
    fn recovery_keeps_everything_when_no_foreign_machine_runs() {
        let owned = machine_name("e631fe6740eb4a1abb4e9faf78c1c51c");
        let machines = vec![machine(owned.as_str(), true), machine("idle-vm", false)];
        assert!(stop_targets(&machines, &owned).is_empty());
    }
    #[test]
    fn machine_switch_requires_known_container_states() {
        assert!(container_is_running(&serde_json::json!({"State":"running"})).unwrap());
        assert!(container_is_running(&serde_json::json!({"Status":"Up 2 minutes"})).unwrap());
        assert!(!container_is_running(&serde_json::json!({"State":"exited"})).unwrap());
        assert!(container_is_running(&serde_json::json!({"State":"unknown"})).is_err());
        assert!(container_is_running(&serde_json::json!({})).is_err());
    }
    #[test]
    fn only_actionable_connection_failures_map_to_busy() {
        assert!(blocked("runtime_command"));
        assert!(blocked("timeout"));
        assert!(!blocked("cancelled"));
        assert!(!blocked("machine_resources"));
        assert!(!blocked("storage"));
    }
}
