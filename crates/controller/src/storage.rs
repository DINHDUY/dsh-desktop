use crate::{
    error::{Error, Result},
    manifest::Release,
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub owner: String,
    pub active: Option<Release>,
    pub previous: Option<Release>,
    pub ready: Option<Release>,
    pub highest_sequence: u64,
    pub failed_sequence: Option<u64>,
    pub update_hours: u64,
    pub cache_budget: u64,
    pub background: bool,
    pub subnet: Option<u8>,
    /// Desired egress exceptions (endpoint services). Missing in version
    /// 1.0.0 settings, which therefore migrate to the secure default: no
    /// additional blocks, no endpoint exceptions.
    #[serde(default)]
    pub network_policy: crate::compose::NetworkPolicy,
    /// The policy last verified as actually applied by isolation checks.
    /// Missing means unknown until the next verified launch; persisted state
    /// alone is never evidence of isolation.
    #[serde(default)]
    pub applied_network: Option<crate::compose::NetworkPolicy>,
    /// Legacy IP-only exceptions preserved as disabled pending entries after
    /// migration. They are never applied; the interface asks the user to
    /// choose protocol and ports before any of them can activate.
    #[serde(default)]
    pub pending_exceptions: Vec<crate::compose::PendingException>,
    /// True once legacy IP-only settings have been migrated. The raw pre-
    /// migration file is preserved alongside for recovery.
    #[serde(default)]
    pub migrated_from_ip_only: bool,
    /// Optional host folder bind-mounted read-write at the container's
    /// `/data`. Missing means unmapped: the container keeps its persistent
    /// session volume, which is the default.
    #[serde(default)]
    pub data_mount: Option<String>,
    /// The data mount last verified as actually applied at launch.
    #[serde(default)]
    pub applied_data_mount: Option<String>,
    /// Additional host folders mounted under /mnt by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named_mounts: Vec<crate::compose::NamedMount>,
    /// Additional mounts verified on the last launch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_named_mounts: Vec<crate::compose::NamedMount>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            owner: uuid::Uuid::new_v4().simple().to_string(),
            active: None,
            previous: None,
            ready: None,
            highest_sequence: 0,
            failed_sequence: None,
            update_hours: 6,
            cache_budget: 12 * 1024 * 1024 * 1024,
            background: false,
            subnet: None,
            network_policy: crate::compose::NetworkPolicy::default(),
            applied_network: None,
            pending_exceptions: Vec::new(),
            migrated_from_ip_only: false,
            data_mount: None,
            applied_data_mount: None,
            named_mounts: Vec::new(),
            applied_named_mounts: Vec::new(),
        }
    }
}
/// The lock lives as long as this store, preventing duplicate resource ownership across processes.
pub struct Store {
    pub data: PathBuf,
    pub cache: PathBuf,
    _lock: File,
}
impl Store {
    pub fn open(data: PathBuf, cache: PathBuf) -> Result<Self> {
        fs::create_dir_all(&data).map_err(Error::io)?;
        fs::create_dir_all(&cache).map_err(Error::io)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(data.join("instance.lock"))
            .map_err(Error::io)?;
        lock.try_lock_exclusive().map_err(|_| {
            Error::new(
                "already_running",
                "Another desktop instance owns this sandbox. Open its window.",
            )
        })?;
        Ok(Self {
            data,
            cache,
            _lock: lock,
        })
    }
    pub fn settings(&self) -> Result<Settings> {
        let file = self.data.join("settings.json");
        if !file.exists() {
            let settings = Settings::default();
            self.save(&settings)?;
            return Ok(settings);
        }
        let settings = self.load_settings(&file)?;
        if !crate::manifest::identifier(&settings.owner)
            || settings.update_hours == 0
            || settings.update_hours > 168
        {
            return Err(Error::new(
                "settings",
                "Settings contain invalid ownership or update values. Preserve application data before repair.",
            ));
        }
        Ok(settings)
    }
    fn load_settings(&self, file: &Path) -> Result<Settings> {
        let raw = fs::read(file).map_err(Error::io)?;
        let value: serde_json::Value = serde_json::from_slice(&raw).map_err(|_| {
            Error::new(
                "settings",
                "Settings are damaged. Preserve application data before repairing the installation.",
            )
        })?;
        let mut migration = crate::compose::Migration::default();
        let mut settings_value = value.clone();
        if let Some(policies) = settings_value
            .get_mut("network_policy")
            .and_then(serde_json::Value::as_object_mut)
        {
            let policy = crate::compose::NetworkPolicy::deserialize_stored(
                &serde_json::Value::Object(policies.clone()),
                &mut migration,
            )?;
            *policies = serde_json::to_value(&policy)
                .map_err(|_| Error::io(std::io::Error::other("policy")))?
                .as_object()
                .ok_or_else(|| Error::io(std::io::Error::other("policy")))?
                .clone();
        }
        if migration.legacy {
            // Secure migration: legacy IP-only exceptions cannot be converted
            // to port-scoped rules without user input. Preserve the original
            // file verbatim for recovery, withhold all legacy exceptions, and
            // mark the applied network unknown so the next launch must verify
            // the new enforcement before anything is trusted.
            let backup = self.data.join("settings.pre-migration.json");
            if !backup.exists() {
                atomic(&backup, &raw)?;
            }
            if let Some(object) = settings_value.as_object_mut() {
                object.insert(
                    "pending_exceptions".to_owned(),
                    serde_json::to_value(migration.pending.clone().unwrap_or_default())
                        .map_err(|_| Error::io(std::io::Error::other("pending")))?,
                );
                object.insert(
                    "migrated_from_ip_only".to_owned(),
                    serde_json::Value::Bool(true),
                );
                object.insert("applied_network".to_owned(), serde_json::Value::Null);
            }
        }
        let settings: Settings = serde_json::from_value(settings_value).map_err(|_| {
            Error::new(
                "settings",
                "Settings are damaged. Preserve application data before repairing the installation.",
            )
        })?;
        Ok(settings)
    }
    pub fn save(&self, settings: &Settings) -> Result<()> {
        self.json("settings.json", settings)
    }
    pub fn json(&self, name: &str, value: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(value)
            .map_err(|_| Error::new("storage", "Cannot encode application state."))?;
        atomic(&self.data.join(name), &bytes)
    }
    pub fn archive(&self, release: &Release, id: &str) -> PathBuf {
        self.cache
            .join(release.platform.replace('/', "-"))
            .join(
                release.images[id]
                    .config_digest
                    .trim_start_matches("sha256:"),
            )
            .join(&release.images[id].archive)
    }
    pub fn space(&self, required: u64, budget: u64) -> Result<()> {
        let available = fs2::available_space(&self.cache).map_err(Error::io)?;
        if required > budget || available < required.saturating_add(256 * 1024 * 1024) {
            return Err(Error::new(
                "disk_space",
                "There is not enough space to stage this release while retaining recovery images. Free cache space or increase the budget.",
            ));
        }
        Ok(())
    }
    /// Only digest directories in this app cache may be removed; active/previous/staged archives are pinned.
    pub fn cleanup(&self, settings: &Settings) -> Result<()> {
        let mut retained = std::collections::BTreeSet::new();
        for release in [&settings.active, &settings.previous, &settings.ready]
            .into_iter()
            .flatten()
        {
            for id in release.images.keys() {
                retained.insert(
                    self.archive(release, id)
                        .parent()
                        .expect("archive parent")
                        .to_path_buf(),
                );
            }
        }
        for arch in ["linux-amd64", "linux-arm64"] {
            let root = self.cache.join(arch);
            if !root.exists() {
                continue;
            }
            for entry in fs::read_dir(root).map_err(Error::io)? {
                let entry = entry.map_err(Error::io)?;
                if entry.file_type().map_err(Error::io)?.is_dir()
                    && !retained.contains(&entry.path())
                {
                    fs::remove_dir_all(entry.path()).map_err(Error::io)?;
                }
            }
        }
        Ok(())
    }
}
pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::io(std::io::Error::other("no parent")))?;
    fs::create_dir_all(parent).map_err(Error::io)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(Error::io)?;
    temp.write_all(bytes).map_err(Error::io)?;
    temp.as_file().sync_all().map_err(Error::io)?;
    temp.persist(path).map_err(|e| Error::io(e.error))?;
    #[cfg(unix)]
    File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(Error::io)?;
    Ok(())
}
