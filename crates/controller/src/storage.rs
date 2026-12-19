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
    /// Desired egress exceptions. Missing in version 1.0.0 settings, which
    /// therefore migrate to the secure default: no additional blocks, no
    /// allowed hosts.
    #[serde(default)]
    pub network_policy: crate::compose::NetworkPolicy,
    /// The policy last verified as actually applied by isolation checks.
    /// Missing means unknown until the next verified launch; persisted state
    /// alone is never evidence of isolation.
    #[serde(default)]
    pub applied_network: Option<crate::compose::NetworkPolicy>,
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
        let settings: Settings = serde_json::from_slice(&fs::read(file).map_err(Error::io)?)
            .map_err(|_| Error::new("settings", "Settings are damaged. Preserve application data before repairing the installation."))?;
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
