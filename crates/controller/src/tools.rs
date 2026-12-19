//! Verified, complete native tool bundles, installed privately without archive links.
use crate::{
    error::{Error, Result},
    manifest::file_checksum,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub bytes: u64,
    pub sha256: String,
    pub executable: bool,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub schema: u32,
    pub platform: String,
    pub podman: Option<String>,
    pub provider: String,
    pub files: BTreeMap<String, File>,
}
pub fn platform() -> String {
    format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH)
}
/// Install the matching archive from trusted app resources without network access.
pub fn bundled(resources: &Path, directory: &Path) -> Result<Option<(Option<PathBuf>, PathBuf)>> {
    let name = format!("tools-{}.tar", platform().replace('/', "-"));
    let archive = resources.join("tools").join(&name);
    if !archive.exists() {
        return Ok(None);
    }
    let checksum = std::fs::read_to_string(resources.join("tools").join(format!("{name}.sha256")))
        .map_err(Error::io)?;
    install(&archive, checksum.trim(), directory).map(Some)
}
fn relative(path: &str) -> bool {
    !path.is_empty()
        && path.len() < 240
        && !path.contains(['\\', ':'])
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        && !path.split('/').any(|p| p.starts_with('.') || p.is_empty())
}
fn verify(root: &Path) -> Result<Bundle> {
    let bytes = std::fs::read(root.join("bundle.json")).map_err(Error::io)?;
    if bytes.len() > 1024 * 1024 {
        return Err(Error::invalid(
            "Runtime file metadata exceeds its size limit.",
        ));
    }
    let bundle: Bundle = serde_json::from_slice(&bytes)
        .map_err(|_| Error::invalid("Runtime file metadata is invalid."))?;
    if bundle.schema != 1 || bundle.platform != platform() || bundle.files.len() > 10000 {
        return Err(Error::invalid(
            "Runtime tools do not match this desktop platform.",
        ));
    }
    for (name, file) in &bundle.files {
        if !relative(name)
            || file.bytes > 1024 * 1024 * 1024
            || !crate::manifest::digest(&format!("sha256:{}", file.sha256))
        {
            return Err(Error::invalid("Runtime file metadata is unsafe."));
        }
        let path = root.join(name);
        if !std::fs::symlink_metadata(&path)
            .map_err(Error::io)?
            .file_type()
            .is_file()
            || file_checksum(&path)? != (file.bytes, file.sha256.clone())
        {
            return Err(Error::new(
                "runtime_signature",
                "Private runtime files failed verification. Repair runtime setup.",
            ));
        }
    }
    for executable in std::iter::once(&bundle.provider).chain(bundle.podman.iter()) {
        if !bundle.files.get(executable).is_some_and(|f| f.executable) {
            return Err(Error::invalid("A required runtime executable is missing."));
        }
    }
    Ok(bundle)
}
/// Caller must supply the trusted archive checksum. No extraction occurs before verification.
pub fn install(
    archive: &Path,
    sha256: &str,
    directory: &Path,
) -> Result<(Option<PathBuf>, PathBuf)> {
    if !crate::manifest::digest(&format!("sha256:{sha256}")) || file_checksum(archive)?.1 != sha256
    {
        return Err(Error::new(
            "runtime_signature",
            "The runtime bundle checksum is invalid.",
        ));
    }
    let destination = directory.join(sha256);
    if destination.exists() {
        return installed(sha256, directory);
    }
    std::fs::create_dir_all(directory).map_err(Error::io)?;
    let temporary = tempfile::tempdir_in(directory).map_err(Error::io)?;
    let mut tar = tar::Archive::new(std::fs::File::open(archive).map_err(Error::io)?);
    let mut total = 0u64;
    let mut count = 0;
    for entry in tar.entries().map_err(Error::io)? {
        let mut entry = entry.map_err(Error::io)?;
        let name = entry
            .path()
            .map_err(Error::io)?
            .to_string_lossy()
            .into_owned();
        let kind = entry.header().entry_type();
        total = total.saturating_add(entry.size());
        count += 1;
        if !relative(&name)
            || !(kind.is_file() || kind.is_dir())
            || total > 2 * 1024 * 1024 * 1024
            || count > 10001
        {
            return Err(Error::invalid(
                "Runtime archive contains unsupported paths, links or sizes.",
            ));
        }
        let path = temporary.path().join(&name);
        if kind.is_dir() {
            std::fs::create_dir_all(path).map_err(Error::io)?;
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(Error::io)?;
            }
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(Error::io)?;
            std::io::copy(&mut entry, &mut output).map_err(Error::io)?;
            output.sync_all().map_err(Error::io)?;
        }
    }
    #[cfg(unix)]
    let bundle = verify(temporary.path())?;
    // On non-_unix targets the verification result has no further use.
    #[cfg(not(unix))]
    verify(temporary.path())?;
    #[cfg(unix)]
    for (name, file) in &bundle.files {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            temporary.path().join(name),
            std::fs::Permissions::from_mode(if file.executable { 0o700 } else { 0o600 }),
        )
        .map_err(Error::io)?;
    }
    std::fs::rename(temporary.path(), &destination).map_err(Error::io)?;
    installed(sha256, directory)
}
/// Verified private tools survive loss of disposable download archives.
pub fn installed(sha256: &str, directory: &Path) -> Result<(Option<PathBuf>, PathBuf)> {
    if !crate::manifest::digest(&format!("sha256:{sha256}")) {
        return Err(Error::invalid("The installed runtime identity is invalid."));
    }
    let destination = directory.join(sha256);
    let bundle = verify(&destination)?;
    if let Some(podman) = &bundle.podman {
        let bin = destination
            .join(podman)
            .parent()
            .expect("runtime executable directory")
            .to_owned();
        let mut config = format!(
            "[engine]\nhelper_binaries_dir = [{}]\n",
            serde_json::to_string(&bin.to_string_lossy())
                .map_err(|_| Error::invalid("Invalid helper directory"))?
        );
        if bin.join("crun").is_file() {
            config.push_str(&format!(
                "runtime = \"crun\"\n[engine.runtimes]\ncrun = [{}]\n",
                serde_json::to_string(&bin.join("crun").to_string_lossy())
                    .map_err(|_| Error::invalid("Invalid runtime path"))?
            ));
        }
        crate::storage::atomic(
            &destination.join("desktop-containers.conf"),
            config.as_bytes(),
        )?;
    }
    Ok((
        bundle.podman.map(|p| destination.join(p)),
        destination.join(bundle.provider),
    ))
}
pub fn configuration(executable: &Path) -> Option<PathBuf> {
    executable.ancestors().take(6).find_map(|directory| {
        let name = directory.file_name()?.to_str()?;
        let config = directory.join("desktop-containers.conf");
        (name.len() == 64
            && name.bytes().all(|b| b.is_ascii_hexdigit())
            && directory.join("bundle.json").is_file()
            && config.is_file())
        .then_some(config)
    })
}
