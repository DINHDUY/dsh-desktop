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
    let machine = machine_name(owner);
    let mut list = runner.command();
    list.args(["machine", "list", "--format", "json"]);
    let machines: serde_json::Value = serde_json::from_slice(&execute(list, 30, &cancel).await?)
        .map_err(|_| Error::new("machine", "Cannot inspect Podman machines."))?;
    let existing = machines
        .as_array()
        .and_then(|a| a.iter().find(|m| m["Name"] == machine));
    let record = store.data.join("machine.json");
    let recorded = std::fs::read(&record)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    if existing.is_some() && !recorded.is_some_and(|r| r["name"] == machine && r["owner"] == owner)
    {
        return Err(Error::new(
            "ownership",
            "A machine with this name exists without an app ownership record. Preserve it and repair setup.",
        ));
    }
    if existing.is_none() {
        let artifact = delivery.machine.as_ref().ok_or_else(||Error::new("machine_image", "The verified machine image is missing. Configure runtime delivery or repair the installation."))?;
        let image = download(artifact, &store.cache.join("runtime"), &cancel).await?;
        store.json(
            "machine.json",
            &serde_json::json!({"name":machine,"owner":owner,"state":"creating"}),
        )?;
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
            "--volume",
            "",
            "--image",
        ])
        .arg(image)
        .arg(&machine);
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
        execute(start, 180, &cancel).await?;
    }
    store.json(
        "machine.json",
        &serde_json::json!({"name":machine,"owner":owner,"state":"ready"}),
    )?;
    let runner = Runner {
        connection: Some(machine),
        ..runner
    };
    let info = runner.json(&["info", "--format", "json"]).await?;
    validate_version(info["version"]["Version"].as_str().unwrap_or_default())?;
    if info["host"]["security"]["rootless"] != true {
        return Err(Error::new(
            "rootless_required",
            "The app machine must use a rootless Podman connection.",
        ));
    }
    Ok(runner)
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
    download(
        delivery.provider.as_ref().ok_or_else(|| {
            Error::new(
                "provider_required",
                "The pinned compose helper is missing. Repair runtime tools, then retry.",
            )
        })?,
        private,
        cancel,
    )
    .await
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
