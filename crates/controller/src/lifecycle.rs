use crate::{
    auth, compose,
    error::{Error, Result},
    firewall,
    firewall::{GUARD_MEMORY_LIMIT, GUARD_NANO_CPUS, GUARD_PIDS_LIMIT},
    images,
    manifest::{Release, platform},
    process::Runner,
    runtime::{self, Delivery},
    storage::{Settings, Store, atomic},
    updates::{self, Check, UpdateConfig},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
/// Which first-run runtime condition the setup window asked to recover.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryKind {
    /// The verified Podman package was downloaded and handed to the OS installer.
    PodmanInstall,
    /// The pinned podman-compose helper is missing from the tools.
    HelperInstall,
    /// A foreign Podman machine blocks the app's connection.
    StopMachine,
}
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Provisioning,
    Importing,
    Starting,
    Ready,
    Stopping,
    Recovering,
    Failed,
}
/// Lifecycle steps reported to the interface while the sandbox starts or
/// stops. Labels are compile-time constants: only observable state crosses
/// the native boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Podman,
    Isolation,
    Images,
    Policy,
    Containers,
    Health,
    Ready,
    Session,
}
impl Step {
    const ALL: [Step; 8] = [
        Step::Podman,
        Step::Images,
        Step::Policy,
        Step::Session,
        Step::Containers,
        Step::Isolation,
        Step::Health,
        Step::Ready,
    ];
}
/// One lifecycle step as rendered by the interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepView {
    pub id: Step,
    pub state: StepState,
}
#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub phase: Phase,
    pub failure: Option<Error>,
    pub update: String,
    pub release: Option<String>,
    pub background: bool,
    /// Per-step lifecycle progress; the interface renders owned labels.
    pub steps: Vec<StepView>,
    /// True when the desired network policy differs from the verified applied
    /// policy while the sandbox is ready. Applying always requires an
    /// explicit, safe restart; settings edits never restart automatically.
    pub restart_required: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Transaction {
    previous: Release,
    next: Release,
    backup: String,
    state: String,
    backup_bytes: u64,
    backup_sha256: String,
}
/// Synchronous status observer; callbacks must not reenter lifecycle operations.
pub type StatusObserver = std::sync::Arc<dyn Fn(&Status) + Send + Sync>;
/// One diagnostic line for the interface log feed.
#[derive(Clone, Debug, Serialize)]
pub struct LogLine {
    pub source: &'static str,
    pub line: String,
}
/// Synchronous log observer; startup tokens are redacted before delivery.
pub type LogObserver = std::sync::Arc<dyn Fn(&[LogLine]) + Send + Sync>;
impl Step {
    /// The full ordered step list in its pending state.
    pub fn pending() -> Vec<StepView> {
        Self::ALL
            .iter()
            .map(|step| StepView {
                id: *step,
                state: StepState::Pending,
            })
            .collect()
    }
}
/// Replaces startup tokens so diagnostics can never carry them (product
/// invariant); the token syntax matches the log marker `auth::token` reads.
pub fn redact(line: &str) -> String {
    if !line.contains("token=") {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(position) = rest.find("token=") {
        out.push_str(&rest[..position]);
        out.push_str("token=[redacted]");
        let value = &rest[position + "token=".len()..];
        let end = value
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(value.len());
        rest = &value[end..];
    }
    out.push_str(rest);
    out
}
pub struct Controller {
    pub store: Store,
    pub settings: Settings,
    pub status: Status,
    pub resources: PathBuf,
    pub runner: Option<Runner>,
    pub delivery: Delivery,
    pub updates: UpdateConfig,
    pub port: Option<u16>,
    pub cancel: CancellationToken,
    etag: Option<String>,
    development: bool,
    pub observer: Option<StatusObserver>,
    pub log_observer: Option<LogObserver>,
    log_since: Option<u64>,
}
impl Controller {
    pub fn new(
        store: Store,
        resources: PathBuf,
        delivery: Delivery,
        updates: UpdateConfig,
        development: bool,
    ) -> Result<Self> {
        let settings = store.settings()?;
        let status = Status {
            background: settings.background,
            update: if settings.failed_sequence.is_some() {
                "rolled_back".into()
            } else {
                String::new()
            },
            steps: Step::pending(),
            ..Status::default()
        };
        Ok(Self {
            store,
            settings,
            status,
            resources,
            runner: None,
            delivery,
            updates,
            port: None,
            cancel: CancellationToken::new(),
            etag: None,
            development,
            observer: None,
            log_observer: None,
            log_since: None,
        })
    }
    fn transition(&mut self, phase: Phase) {
        // Desired settings that differ from what the last verified launch
        // applied only demand an explicit restart once the sandbox is ready.
        self.status.restart_required = phase == Phase::Ready
            && (self.settings.applied_network.as_ref() != Some(&self.settings.network_policy)
                || self.settings.applied_data_mount.as_deref()
                    != self.settings.data_mount.as_deref()
                || self.settings.applied_named_mounts != self.settings.named_mounts);
        self.status.phase = phase;
        if let Some(observer) = &self.observer {
            observer(&self.status);
        }
    }
    /// Moves one lifecycle step to a new state and notifies the observer.
    fn step(&mut self, step: Step, state: StepState) {
        if let Some(entry) = self.status.steps.iter_mut().find(|entry| entry.id == step) {
            entry.state = state;
        }
        if let Some(observer) = &self.observer {
            observer(&self.status);
        }
    }
    /// Emits one redacted diagnostic line to the log observer, if any.
    fn log(&self, source: &'static str, text: &str) {
        let Some(observer) = &self.log_observer else {
            return;
        };
        observer(&[LogLine {
            source,
            line: redact(text),
        }]);
    }
    /// Emits every line of captured process output to the log observer.
    fn log_output(&self, source: &'static str, output: &[u8]) {
        let lines: Vec<LogLine> = String::from_utf8_lossy(output)
            .lines()
            .map(|line| LogLine {
                source,
                line: redact(line),
            })
            .filter(|line| !line.line.trim().is_empty())
            .collect();
        if let Some(observer) = &self.log_observer
            && !lines.is_empty()
        {
            observer(&lines);
        }
    }
    pub async fn start(&mut self) -> Result<String> {
        if self.status.phase == Phase::Ready {
            return self.current_url().await;
        }
        self.status.failure = None;
        self.status.steps = Step::pending();
        self.log_since = None;
        let result = self.start_inner().await;
        if let Err(error) = &result {
            // Mark any step still running as failed so the interface shows
            // exactly where startup stopped.
            for entry in self
                .status
                .steps
                .iter_mut()
                .filter(|entry| entry.state == StepState::Running)
            {
                entry.state = StepState::Failed;
            }
            self.transition(Phase::Failed);
            self.status.failure = Some(error.clone());
            // Cancellation cleanup uses a fresh token so owned resources can still be stopped.
            if let Some(runner) = &mut self.runner {
                runner.cancel = CancellationToken::new();
            }
            if let Err(cleanup) = self.stop_owned().await {
                self.status.failure = Some(Error::new(
                    "cleanup_failed",
                    format!(
                        "{} The owned sandbox could not be stopped. Retry stop before starting again.",
                        cleanup.message
                    ),
                ));
            }
        }
        result
    }
    async fn start_inner(&mut self) -> Result<String> {
        self.transition(Phase::Provisioning);
        self.step(Step::Podman, StepState::Running);
        self.container_named_mounts()?;
        if let Some(runner) = &mut self.runner {
            runner.cancel = self.cancel.clone();
        }
        if let Some(runner) = &self.runner {
            match runner.json(&["info", "--format", "json"]).await {
                Ok(info) => {
                    runtime::validate_version(
                        info["version"]["Version"].as_str().unwrap_or_default(),
                    )?;
                    if info["host"]["security"]["rootless"] != true {
                        return Err(Error::new(
                            "rootless_required",
                            "The selected runtime is no longer rootless. Repair setup before restarting.",
                        ));
                    }
                }
                Err(_) => self.runner = None,
            }
        }
        if self.runner.is_none() {
            self.runner = Some(
                runtime::discover(
                    &self.store,
                    self.resources
                        .parent()
                        .ok_or_else(|| Error::invalid("Missing runtime resource directory."))?,
                    &self.settings.owner,
                    &self.delivery,
                    self.cancel.clone(),
                )
                .await?,
            );
        }
        if let Some(runner) = &mut self.runner {
            runner.cancel = self.cancel.clone();
        }
        self.ensure_machine_share().await?;
        self.step(Step::Podman, StepState::Done);
        self.recover_transaction().await?;
        // A first start adopts the packaged bundle. A development build also
        // re-adopts it on every start: the packaged resources are the
        // authoritative build input, and an older stored release (for example
        // one saved before a topology change) can no longer be rendered by
        // this build. Pending update transactions keep priority.
        let consult = consult_packaged(
            self.settings.active.as_ref(),
            self.development,
            pending_transaction(&self.settings),
        ) || (!self.development
            && !stored_release_is_launchable(
                self.settings.active.as_ref(),
                platform()?,
                env!("CARGO_PKG_VERSION"),
            ));
        if consult {
            let bytes = std::fs::read(self.resources.join("manifest.json")).map_err(|_| {
                Error::new(
                    "bundle_missing",
                    "This build has no packaged image release. Prepare release resources and rebuild the installer.",
                )
            })?;
            let packaged: Release = serde_json::from_slice(&bytes)
                .map_err(|_| Error::invalid("The installed image manifest is invalid."))?;
            packaged.validate(platform()?, env!("CARGO_PKG_VERSION"), self.development)?;
            if changed_release(self.settings.active.as_ref(), &packaged) {
                self.settings.highest_sequence =
                    self.settings.highest_sequence.max(packaged.sequence);
                self.settings.active = Some(packaged);
                self.store.save(&self.settings)?;
            }
        }
        if self.settings.ready.is_some() {
            return self.activate().await;
        }
        let release = self.settings.active.clone().expect("active release");
        self.launch(&release).await
    }
    async fn launch(&mut self, release: &Release) -> Result<String> {
        release.validate(platform()?, env!("CARGO_PKG_VERSION"), self.development)?;
        let data_mount = self.settings.data_mount.clone();
        let named_mounts = self.settings.named_mounts.clone();
        let container_named_mounts = self.container_named_mounts()?;
        let container_data_mount = data_mount
            .as_deref()
            .map(|path| runtime::container_data_mount_path(std::path::Path::new(path)))
            .transpose()?;
        self.transition(Phase::Importing);
        self.step(Step::Images, StepState::Running);
        images::ensure(
            self.runner()?,
            &self.store,
            &self.resources,
            release,
            &self.settings.owner,
        )
        .await?;
        self.step(Step::Images, StepState::Done);
        self.log(
            "controller",
            &format!("Loading images for {}.", release.version),
        );
        self.stop_owned().await?;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 8080))
            .or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0)))
            .map_err(Error::io)?;
        let port = listener.local_addr().map_err(Error::io)?.port();
        self.step(Step::Policy, StepState::Running);
        let subnet = self.select_subnet().await?;
        let policy = compose::validate_policy(&self.settings.network_policy, Some(subnet))?;
        let rendered = compose::prepare(
            release,
            &self.settings.owner,
            port,
            subnet,
            &policy,
            container_data_mount.as_deref(),
            &container_named_mounts,
        )?;
        let path = self.store.data.join("compose.yml");
        atomic(&path, rendered.as_bytes())?;
        self.reconcile_network(subnet, &policy).await?;
        self.step(Step::Policy, StepState::Done);
        self.step(Step::Session, StepState::Running);
        self.prepare_volume().await?;
        self.step(Step::Session, StepState::Done);
        self.port = Some(port);
        self.transition(Phase::Starting);
        // Podman's forwarding process cannot inherit this listener. A bind race fails startup safely.
        drop(listener);
        self.step(Step::Containers, StepState::Running);
        self.log(
            "controller",
            &format!("Starting containers on 127.0.0.1:{port}."),
        );
        let output = self
            .runner()?
            .compose(
                &path,
                &self.project(),
                &[
                    "up",
                    "-d",
                    "--no-build",
                    "--pull",
                    "never",
                    "--force-recreate",
                ],
            )
            .await?;
        self.log_output("compose", &output);
        self.step(Step::Containers, StepState::Done);
        self.step(Step::Isolation, StepState::Running);
        self.verify_isolation(release).await?;
        self.step(Step::Isolation, StepState::Done);
        // Only a verified launch records the settings as applied; a failed
        // startup keeps the desired settings pending and the sessions intact.
        let applied = self.settings.applied_network.as_ref() != Some(&policy)
            || self.settings.applied_data_mount.as_deref() != data_mount.as_deref()
            || self.settings.applied_named_mounts != named_mounts;
        if applied {
            self.settings.applied_network = Some(policy);
            self.settings.applied_data_mount = data_mount;
            self.settings.applied_named_mounts = named_mounts;
            self.store.save(&self.settings)?;
        }
        self.step(Step::Health, StepState::Running);
        let url = self.wait_ready().await?;
        self.step(Step::Health, StepState::Done);
        self.step(Step::Ready, StepState::Done);
        self.transition(Phase::Ready);
        self.status.release = Some(release.version.clone());
        self.log_since = Some(0);
        Ok(url)
    }
    /// Validate and persist the desired network policy. Running networks are
    /// never touched: changes apply only at the next start or explicit restart.
    pub fn set_network_policy(&mut self, policy: compose::NetworkPolicy) -> Result<()> {
        let policy = compose::validate_policy(&policy, self.settings.subnet)?;
        self.settings.network_policy = policy;
        self.store.save(&self.settings)?;
        let phase = self.status.phase.clone();
        self.transition(phase);
        Ok(())
    }
    /// Validate and persist the desired host folder for the container's
    /// `/data` mount. `None` removes the mapping: the container keeps its
    /// persistent session volume. A running container is never touched; the
    /// change applies at the next start or explicit restart.
    pub fn set_data_mount(&mut self, path: Option<&str>) -> Result<()> {
        let path = match path.map(str::trim).filter(|p| !p.is_empty()) {
            None => None,
            Some(path) => {
                let canonical = compose::validate_data_mount(
                    path,
                    &[self.store.data.clone(), self.store.cache.clone()],
                )?;
                runtime::container_data_mount_path(&canonical)?;
                Some(canonical.to_string_lossy().into_owned())
            }
        };
        self.settings.data_mount = path;
        self.store.save(&self.settings)?;
        let phase = self.status.phase.clone();
        self.transition(phase);
        Ok(())
    }
    /// Add, replace, or remove a named host folder without changing the running container.
    pub fn set_named_mount(&mut self, name: &str, path: Option<&str>) -> Result<()> {
        let mut mounts = self.settings.named_mounts.clone();
        let index = mounts.iter().position(|mount| mount.name == name);
        if let Some(path) = path {
            let canonical = compose::validate_data_mount(
                path,
                &[self.store.data.clone(), self.store.cache.clone()],
            )?;
            runtime::container_data_mount_path(&canonical)?;
            let mount = compose::NamedMount {
                name: name.to_owned(),
                path: canonical
                    .to_str()
                    .ok_or_else(|| Error::invalid("The folder path is not valid UTF-8."))?
                    .to_owned(),
            };
            if let Some(index) = index {
                mounts[index] = mount;
            } else {
                mounts.push(mount);
            }
        } else if let Some(index) = index {
            mounts.remove(index);
        } else {
            return Err(Error::invalid("The named host folder was not found."));
        }
        mounts.sort_by(|a, b| a.name.cmp(&b.name));
        compose::validate_named_mounts(&mounts)?;
        let mut settings = self.settings.clone();
        settings.named_mounts = mounts;
        self.store.save(&settings)?;
        self.settings = settings;
        self.transition(self.status.phase.clone());
        Ok(())
    }
    fn container_named_mounts(&self) -> Result<Vec<compose::NamedMount>> {
        compose::validate_named_mounts(&self.settings.named_mounts)?;
        self.settings
            .named_mounts
            .iter()
            .map(|mount| {
                let canonical = compose::validate_data_mount(
                    &mount.path,
                    &[self.store.data.clone(), self.store.cache.clone()],
                )?;
                if canonical.to_str() != Some(mount.path.as_str()) {
                    return Err(Error::invalid(
                        "A saved host folder changed location. Select it again.",
                    ));
                }
                Ok(compose::NamedMount {
                    name: mount.name.clone(),
                    path: runtime::container_data_mount_path(&canonical)?,
                })
            })
            .collect()
    }
    async fn ensure_machine_share(&mut self) -> Result<()> {
        if !cfg!(target_os = "macos") {
            return Ok(());
        }
        if let Some(migration) = runtime::pending_machine_migration(&self.store)? {
            let backup = self.store.data.join(&migration.backup);
            let checksum = match crate::manifest::file_checksum(&backup) {
                Ok(checksum) => checksum,
                Err(error) => return self.recover_machine_migration(error, true).await,
            };
            if checksum != (migration.bytes, migration.sha256) {
                return self
                    .recover_machine_migration(
                        Error::new(
                            "machine_migration",
                            "The session backup checksum does not match. The previous Podman machine is preserved; repair migration before retrying.",
                        ),
                        true,
                    )
                    .await;
            }
            if let Err(error) = self.restore(&migration.backup).await {
                return self.recover_machine_migration(error, false).await;
            }
            runtime::complete_machine_migration(&self.store)?;
            std::fs::remove_file(backup).map_err(Error::io)?;
        }
        let desired_shared_home =
            self.settings.data_mount.is_some() || !self.settings.named_mounts.is_empty();
        if runtime::machine_shares_home(&self.store)? == desired_shared_home {
            return Ok(());
        }
        let owner = self.settings.owner.clone();
        self.prepare_volume().await?;
        self.stop_owned().await?;
        runtime::ensure_no_foreign_running_containers(self.runner()?, &owner).await?;
        let backup_name = "machine-data-migration.tar";
        let backup_path = self.store.data.join(backup_name);
        match std::fs::remove_file(&backup_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::io(error)),
        }
        self.export(backup_name).await?;
        std::fs::File::open(&backup_path)
            .and_then(|file| file.sync_all())
            .map_err(Error::io)?;
        let (bytes, sha256) = crate::manifest::file_checksum(&backup_path)?;
        let source = runtime::begin_machine_migration(
            &self.store,
            &owner,
            desired_shared_home,
            backup_name,
            bytes,
            &sha256,
        )?;
        if let Err(error) = runtime::stop_machine(self.runner()?, &source).await {
            return self.recover_machine_migration(error, false).await;
        }
        self.runner = None;
        let discovered = runtime::discover(
            &self.store,
            self.resources
                .parent()
                .ok_or_else(|| Error::invalid("Missing runtime resource directory."))?,
            &owner,
            &self.delivery,
            self.cancel.clone(),
        )
        .await;
        self.runner = match discovered {
            Ok(runner) => Some(runner),
            Err(error) => return self.recover_machine_migration(error, false).await,
        };
        if let Err(error) = self.restore(backup_name).await {
            return self.recover_machine_migration(error, false).await;
        }
        runtime::complete_machine_migration(&self.store)?;
        std::fs::remove_file(backup_path).map_err(Error::io)?;
        Ok(())
    }
    async fn recover_machine_migration(
        &mut self,
        original: Error,
        preserve_backup: bool,
    ) -> Result<()> {
        let Some(migration) = runtime::rollback_machine_migration(&self.store)? else {
            return Err(original);
        };
        self.runner = None;
        let resources = self
            .resources
            .parent()
            .ok_or_else(|| Error::invalid("Missing runtime resource directory."))?;
        match runtime::discover(
            &self.store,
            resources,
            &self.settings.owner,
            &self.delivery,
            CancellationToken::new(),
        )
        .await
        {
            Ok(runner) => self.runner = Some(runner),
            Err(recovery) => {
                return Err(Error::new(
                    "machine_migration",
                    format!(
                        "{} The previous Podman machine could not be resumed: {}",
                        original.message, recovery.message
                    ),
                ));
            }
        }
        if let Err(recovery) = self.prepare_volume().await {
            return Err(Error::new(
                "machine_migration",
                format!(
                    "{} The previous session volume could not be verified: {}",
                    original.message, recovery.message
                ),
            ));
        }
        if !preserve_backup {
            std::fs::remove_file(self.store.data.join(migration.backup)).map_err(Error::io)?;
        }
        Err(original)
    }
    /// The effective data mount recorded by the last verified launch.
    pub fn applied_data_mount(&self) -> Option<&str> {
        self.settings.applied_data_mount.as_deref()
    }
    /// Collects one batch of container output since the previous poll into
    /// the log observer, redacted. Only meaningful while the sandbox has
    /// started; every returned line is new since the last call.
    pub async fn poll_logs(&mut self) -> Result<()> {
        let name = format!("{}-harness", self.project());
        let since = match self.log_since.take() {
            Some(0) | None => None,
            Some(since) => Some(since),
        };
        let since_text = since.map(|v| v.to_string());
        let args: Vec<&str> = match &since_text {
            None => vec!["logs", "--tail", "400", &name],
            Some(text) => vec!["logs", "--since", text, &name],
        };
        let output = match self.runner()?.podman(&args, 30).await {
            Ok(output) => output,
            Err(_) => {
                // A missing or stopped container simply has no log feed.
                self.log_since = None;
                return Ok(());
            }
        };
        self.log_since = Some(current_unix_nanos());
        self.log_output("container", &output);
        Ok(())
    }
    fn runner(&self) -> Result<&Runner> {
        self.runner
            .as_ref()
            .ok_or_else(|| Error::new("runtime", "Runtime setup has not completed."))
    }
    fn project(&self) -> String {
        format!("dsh-desktop-{}", self.settings.owner)
    }
    fn volume(&self) -> String {
        format!("{}-data", self.project())
    }
    async fn prepare_volume(&self) -> Result<()> {
        let record = self.store.data.join("volume.json");
        if record.exists() {
            let value: serde_json::Value = serde_json::from_slice(
                &std::fs::read(&record).map_err(Error::io)?,
            )
            .map_err(|_| {
                Error::new(
                    "ownership",
                    "Persistent volume ownership is damaged. Preserve app data before repair.",
                )
            })?;
            if value["name"] != self.volume() || value["owner"] != self.settings.owner {
                return Err(Error::new(
                    "ownership",
                    "Persistent volume ownership does not match this installation. Preserve app data before repair.",
                ));
            }
        }
        if self
            .runner()?
            .podman(&["volume", "exists", &self.volume()], 30)
            .await
            .is_err()
        {
            self.runner()?.json(&["info", "--format", "json"]).await?;
            if record.exists() {
                return Err(Error::new(
                    "session_volume_missing",
                    "The persistent session volume is missing. Preserve app data and backups, then restore the volume before retrying. An empty replacement was refused.",
                ));
            }
            self.runner()?
                .podman(
                    &[
                        "volume",
                        "create",
                        "--label",
                        &format!("{}={}", compose::OWNER_LABEL, self.settings.owner),
                        &self.volume(),
                    ],
                    30,
                )
                .await?;
        }
        let volume = self
            .runner()?
            .json(&["volume", "inspect", &self.volume()])
            .await?;
        if volume[0]["Labels"][compose::OWNER_LABEL] != self.settings.owner {
            return Err(Error::new(
                "ownership",
                "A persistent volume with this name belongs to another installation. Startup was rejected before mounting it.",
            ));
        }
        self.store.json(
            "volume.json",
            &serde_json::json!({"name":self.volume(),"owner":self.settings.owner}),
        )?;
        Ok(())
    }
    /// Owned containers in teardown order. Containers that depend on another
    /// owned container are removed first: Podman refuses to remove a
    /// container while dependents exist, and the guard owns the shared
    /// network namespace every other container attaches to.
    async fn owned_containers(&self) -> Result<Vec<String>> {
        let list = self
            .runner()?
            .json(&[
                "ps",
                "--all",
                "--filter",
                &format!("label={}={}", compose::OWNER_LABEL, self.settings.owner),
                "--format",
                "json",
            ])
            .await?;
        let mut containers: Vec<(String, bool)> = list
            .as_array()
            .ok_or_else(|| Error::new("runtime_response", "Cannot enumerate owned containers."))?
            .iter()
            .map(|v| {
                let id = v["Id"]
                    .as_str()
                    .or_else(|| v["ID"].as_str())
                    .ok_or_else(|| {
                        Error::new("runtime_response", "Cannot identify an owned container.")
                    })?
                    .to_owned();
                let guard = v["Names"].as_array().is_some_and(|names| {
                    names
                        .iter()
                        .any(|name| name.as_str().is_some_and(|name| name.ends_with("-guard")))
                });
                Ok((id, guard))
            })
            .collect::<Result<Vec<_>>>()?;
        // Dependents first, the namespace-owning guard last. Ascending key:
        // dependents sort by false (0), the guard by true (1).
        containers.sort_by_key(|(_, guard)| *guard);
        if std::env::var_os("DSH_DEBUG_RUNTIME").is_some() {
            eprintln!("owned teardown order: {containers:?}");
        }
        Ok(containers.into_iter().map(|(id, _)| id).collect())
    }
    async fn stop_owned(&self) -> Result<()> {
        if self.runner.is_none() {
            return Ok(());
        }
        for id in self.owned_containers().await? {
            self.runner()?
                .podman(&["stop", "--time", "15", &id], 45)
                .await?;
            self.runner()?.podman(&["rm", &id], 30).await?;
        }
        Ok(())
    }
    /// One-click first-run remediation for the setup window: each kind
    /// re-enters an existing setup path, never a new setup pipeline.
    /// - PodmanInstall: the verified package was already handed to the OS
    ///   installer, so re-running discovery finds the installed Podman.
    /// - HelperInstall: clears any cached runner so discovery re-resolves
    ///   the compose helper from the verified delivery.
    /// - StopMachine: stops every running Podman machine except the
    ///   app-owned one (foreign stops are authorized only by this explicit
    ///   user action), then re-runs discovery.
    pub async fn recover(&mut self, kind: RecoveryKind) -> Result<()> {
        self.transition(Phase::Provisioning);
        self.status.failure = None;
        let resources = self
            .resources
            .parent()
            .ok_or_else(|| Error::invalid("Missing runtime resource directory."))?
            .to_path_buf();
        let owner = self.settings.owner.clone();
        let cancel = self.cancel.clone();
        let result = match kind {
            RecoveryKind::PodmanInstall | RecoveryKind::HelperInstall => {
                self.runner = None;
                runtime::discover(&self.store, &resources, &owner, &self.delivery, cancel)
                    .await
                    .map(|runner| {
                        self.runner = Some(runner);
                    })
            }
            RecoveryKind::StopMachine => {
                runtime::recover_connection(&self.store, &resources, &owner, cancel.clone())
                    .await?;
                self.runner = None;
                runtime::discover(&self.store, &resources, &owner, &self.delivery, cancel)
                    .await
                    .map(|runner| {
                        self.runner = Some(runner);
                    })
            }
        };
        if let Err(error) = result {
            self.transition(Phase::Failed);
            self.status.failure = Some(error.clone());
            return Err(error);
        }
        self.step(Step::Podman, StepState::Done);
        self.transition(Phase::Idle);
        if let Some(runner) = &mut self.runner {
            runner.cancel = CancellationToken::new();
        }
        Ok(())
    }
    pub async fn stop(&mut self) -> Result<()> {
        self.transition(Phase::Stopping);
        if let Some(runner) = &mut self.runner {
            runner.cancel = CancellationToken::new();
        }
        match self.stop_owned().await {
            Ok(()) => {
                self.transition(Phase::Idle);
                self.port = None;
                Ok(())
            }
            Err(error) => {
                self.transition(Phase::Failed);
                self.status.failure = Some(error.clone());
                Err(error)
            }
        }
    }
    async fn select_subnet(&mut self) -> Result<u8> {
        let networks = self
            .runner()?
            .json(&["network", "ls", "--format", "json"])
            .await?;
        let mut occupied = Vec::new();
        let mut owned_network = None;
        for network in networks
            .as_array()
            .ok_or_else(|| Error::new("network", "Cannot enumerate Podman networks."))?
        {
            let name = network["name"]
                .as_str()
                .ok_or_else(|| Error::new("network", "Cannot identify a Podman network."))?;
            let inspected = self.runner()?.json(&["network", "inspect", name]).await?;
            if name == format!("{}-net", self.project()) {
                if inspected[0]["labels"][compose::OWNER_LABEL] != self.settings.owner {
                    return Err(Error::new(
                        "ownership",
                        "The desktop network is owned by another installation.",
                    ));
                }
                owned_network = Some(inspected[0].clone());
                continue;
            }
            if let Some(subnets) = inspected[0]["subnets"].as_array() {
                for subnet in subnets {
                    if let Some(cidr) = subnet["subnet"].as_str() {
                        occupied.push(cidr.to_owned());
                    }
                }
            }
        }
        let candidates: Vec<u8> = self.settings.subnet.into_iter().chain(210..=250).collect();
        for octet in candidates {
            if occupied.iter().all(|cidr| !overlaps(cidr, octet)) {
                if let Some(network) = &owned_network
                    && network["subnets"][0]["subnet"] != format!("10.89.{octet}.0/24")
                {
                    if !network["containers"]
                        .as_object()
                        .is_some_and(serde_json::Map::is_empty)
                    {
                        return Err(Error::new(
                            "network_busy",
                            "The desktop network is used by another workload. Stop that workload before changing the desktop subnet.",
                        ));
                    }
                    self.runner()?
                        .podman(&["network", "rm", &format!("{}-net", self.project())], 30)
                        .await?;
                }
                self.settings.subnet = Some(octet);
                self.store.save(&self.settings)?;
                return Ok(octet);
            }
        }
        Err(Error::new(
            "network",
            "No isolated desktop subnet is available. Review existing Podman networks.",
        ))
    }
    /// `compose up` reuses an existing network without reapplying `x-podman.routes`,
    /// so a network created by an older release (or a partially provisioned retry)
    /// can carry stale egress routes forever. Recreate an idle owned network whose
    /// routes no longer match the rendered policy; an attached network fails closed.
    async fn reconcile_network(
        &self,
        subnet_octet: u8,
        policy: &compose::NetworkPolicy,
    ) -> Result<()> {
        let name = format!("{}-net", self.project());
        let networks = self
            .runner()?
            .json(&["network", "ls", "--format", "json"])
            .await?;
        let exists = networks
            .as_array()
            .ok_or_else(|| Error::new("network", "Cannot enumerate Podman networks."))?
            .iter()
            .any(|network| network["name"].as_str() == Some(name.as_str()));
        if !exists {
            return Ok(());
        }
        let inspected = self.runner()?.json(&["network", "inspect", &name]).await?;
        let inspected = inspected[0].clone();
        if inspected["labels"][compose::OWNER_LABEL] != self.settings.owner {
            return Err(Error::new(
                "ownership",
                "The desktop network is owned by another installation.",
            ));
        }
        if routes_match_policy(&inspected["routes"], policy, subnet_octet) {
            return Ok(());
        }
        if !inspected["containers"]
            .as_object()
            .is_some_and(serde_json::Map::is_empty)
        {
            return Err(Error::new(
                "network_busy",
                "The desktop network is used by another workload. Stop that workload before replacing its egress routes.",
            ));
        }
        self.runner()?.podman(&["network", "rm", &name], 30).await?;
        Ok(())
    }
    pub async fn verify_isolation(&self, release: &Release) -> Result<()> {
        let port = self
            .port
            .ok_or_else(|| Error::new("port", "The loopback port has not been selected."))?;
        let subnet = self
            .settings
            .subnet
            .ok_or_else(|| Error::new("network", "The desktop subnet is not selected."))?;
        for (service, image) in &release.services {
            let name = format!("{}-{service}", self.project());
            let inspected = self.runner()?.json(&["inspect", &name]).await?;
            let c = &inspected[0];
            let host = &c["HostConfig"];
            let guard = service == "guard";
            let checks = [
                (
                    "ownership",
                    c["Config"]["Labels"][compose::OWNER_LABEL] == self.settings.owner,
                ),
                ("read-only filesystem", host["ReadonlyRootfs"] == true),
                ("privileged mode", host["Privileged"] == false),
                (
                    "memory limit",
                    host["Memory"].as_u64()
                        == Some(if guard {
                            GUARD_MEMORY_LIMIT
                        } else {
                            4 * 1024 * 1024 * 1024
                        }),
                ),
                (
                    "CPU limit",
                    host["NanoCpus"].as_u64()
                        == Some(if guard {
                            GUARD_NANO_CPUS
                        } else {
                            2_000_000_000
                        }),
                ),
                (
                    "process limit",
                    host["PidsLimit"].as_u64() == Some(if guard { GUARD_PIDS_LIMIT } else { 256 }),
                ),
                ("host aliases", c["HostsPath"] == ""),
                ("restart policy", host["RestartPolicy"]["Name"] == "no"),
                (
                    "image identity",
                    c["Image"]
                        .as_str()
                        .unwrap_or_default()
                        .trim_start_matches("sha256:")
                        == release.images[image]
                            .config_digest
                            .trim_start_matches("sha256:"),
                ),
            ];
            if let Some((name, _)) = checks.into_iter().find(|(_, matches)| !matches) {
                return Err(Error::new(
                    "isolation",
                    format!(
                        "The effective {name} restriction does not match the sandbox. Startup was rejected."
                    ),
                ));
            }
            // Capabilities: the guard keeps exactly CAP_NET_ADMIN and nothing
            // else; the harness must have no capabilities at all.
            let expected_caps = if guard {
                "0000000000001000" // CAP_NET_ADMIN (capability 12)
            } else {
                "0000000000000000"
            };
            let process_status = self
                .runner()?
                .podman(&["exec", &name, "cat", "/proc/self/status"], 30)
                .await?;
            let process_status = String::from_utf8_lossy(&process_status);
            for field in ["CapInh:", "CapPrm:", "CapEff:", "CapBnd:", "CapAmb:"] {
                if !process_status.lines().any(|line| {
                    line.strip_prefix(field).is_some_and(|v| {
                        v.trim() == expected_caps || (!guard && v.trim() == "0000000000000000")
                    })
                }) {
                    return Err(Error::new(
                        "isolation",
                        "The effective container capabilities do not match the sandbox role. Startup was rejected.",
                    ));
                }
            }
            // Additional capabilities beyond the role expectation fail closed.
            let added = host["CapAdd"].as_array();
            if guard {
                if added.is_none_or(|caps| caps.len() != 1 || caps[0] != "CAP_NET_ADMIN") {
                    return Err(Error::new(
                        "isolation",
                        "The guard has capabilities other than CAP_NET_ADMIN. Startup was rejected.",
                    ));
                }
            } else if added.is_some_and(|caps| !caps.is_empty()) {
                return Err(Error::new(
                    "isolation",
                    "A sandbox container gained additional capabilities. Startup was rejected.",
                ));
            }
            // Exactly one app-owned network attachment; no host, pasta,
            // slirp or implicit default network. The harness shares the
            // guard's namespace, which Podman reports as the same single
            // attachment; its mode must reference the guard container.
            let networks = c["NetworkSettings"]["Networks"]
                .as_object()
                .ok_or_else(|| Error::new("isolation", "Cannot inspect network attachments."))?;
            let expected_attachment = format!("{}-net", self.project());
            if networks.len() != 1
                || networks
                    .iter()
                    .any(|(id, attachment)| id != &expected_attachment || attachment.is_null())
            {
                return Err(Error::new(
                    "isolation",
                    "A container is attached to an unexpected network. Startup was rejected.",
                ));
            }
            let mode = host["NetworkMode"].as_str().unwrap_or_default();
            if guard {
                if mode != "bridge" && mode != expected_attachment {
                    return Err(Error::new(
                        "isolation",
                        "The guard is not on the default isolated bridge. Startup was rejected.",
                    ));
                }
            } else if !mode.starts_with("container:") {
                return Err(Error::new(
                    "isolation",
                    "The harness does not share the guard network namespace. Startup was rejected.",
                ));
            }
            let network_sysctls = self
                .runner()?
                .podman(
                    &[
                        "exec",
                        &name,
                        "cat",
                        "/proc/sys/net/ipv4/ip_forward",
                        "/proc/sys/net/ipv6/conf/all/disable_ipv6",
                    ],
                    30,
                )
                .await?;
            if network_sysctls != b"0\n1\n" {
                return Err(Error::new(
                    "isolation",
                    "The effective network sysctls do not disable forwarding and IPv6. Startup was rejected.",
                ));
            }
            let security = host["SecurityOpt"].as_array().ok_or_else(|| {
                Error::new("isolation", "Container security options are missing.")
            })?;
            let field = "no-new-privileges";
            if !security.iter().any(|v| {
                v.as_str()
                    .is_some_and(|s| s == field || s == format!("{field}=true"))
            }) {
                return Err(Error::new(
                    "isolation",
                    "Privilege escalation protection is missing.",
                ));
            }
            if guard {
                // Exactly one namespace: the harness must share the guard's.
                let guard_ns = self
                    .runner()?
                    .podman(&["exec", &name, "readlink", "/proc/1/ns/net"], 30)
                    .await?;
                let harness = format!("{}-harness", self.project());
                let harness_ns = self
                    .runner()?
                    .podman(&["exec", &harness, "readlink", "/proc/1/ns/net"], 30)
                    .await?;
                if guard_ns != harness_ns || guard_ns.is_empty() {
                    return Err(Error::new(
                        "isolation",
                        "The harness does not share the guard network namespace. Startup was rejected.",
                    ));
                }
                // The UI port belongs to the guard and binds only 127.0.0.1.
                let ports = host["PortBindings"]["8080/tcp"].as_array().ok_or_else(|| {
                    Error::new("isolation", "The UI loopback binding is missing.")
                })?;
                if ports.len() != 1
                    || ports[0]["HostIp"] != "127.0.0.1"
                    || ports[0]["HostPort"]
                        .as_str()
                        .and_then(|p| p.parse::<u16>().ok())
                        != Some(port)
                {
                    return Err(Error::new(
                        "isolation",
                        "The UI is not bound to the selected loopback port.",
                    ));
                }
            } else {
                if host["PortBindings"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty())
                {
                    return Err(Error::new(
                        "isolation",
                        "The harness published a port outside the guard. Startup was rejected.",
                    ));
                }
            }
            let mounts = c["Mounts"]
                .as_array()
                .ok_or_else(|| Error::new("isolation", "Cannot inspect container mounts."))?;
            // Exactly one persistent volume mount at the session path for the
            // harness, plus only the configured host bind mounts.
            // The guard has no persistent storage.
            let data_source = self
                .settings
                .data_mount
                .as_deref()
                .map(|path| runtime::container_data_mount_path(std::path::Path::new(path)))
                .transpose()?;
            let named_mounts = self.container_named_mounts()?;
            let mut expected_binds = std::collections::BTreeSet::new();
            if !guard {
                if let Some(source) = data_source.as_ref() {
                    expected_binds.insert((source.clone(), "/data".to_owned()));
                }
                for mount in &named_mounts {
                    expected_binds.insert((mount.path.clone(), format!("/mnt/{}", mount.name)));
                }
            }
            let binds = mounts
                .iter()
                .filter(|m| m["Type"] == "bind")
                .collect::<Vec<_>>();
            let actual_binds = binds
                .iter()
                .filter_map(|m| {
                    Some((
                        m["Source"].as_str()?.to_owned(),
                        m["Destination"].as_str()?.to_owned(),
                    ))
                })
                .collect::<std::collections::BTreeSet<_>>();
            if binds.len() != expected_binds.len()
                || actual_binds != expected_binds
                || binds.iter().any(|m| m["RW"] != true)
            {
                return Err(Error::new(
                    "isolation",
                    "The container has an unexpected host mount.",
                ));
            }
            if guard {
                if !mounts.is_empty() {
                    return Err(Error::new(
                        "isolation",
                        "The guard has persistent storage. Startup was rejected.",
                    ));
                }
            } else if mounts.iter().filter(|m| m["Type"] == "volume").count() != 1
                || mounts.iter().any(|m| {
                    m["Type"] == "volume"
                        && (m["Name"] != self.volume() || m["Destination"] != "/home/dshuser/data")
                })
            {
                return Err(Error::new(
                    "isolation",
                    "The container has an unexpected persistent mount.",
                ));
            }
        }
        // The guard firewall must be the exact compiled policy: the self-check
        // reports the digest of the rules it actually installed, and a
        // health status alone is never sufficient evidence.
        let policy = compose::validate_policy(&self.settings.network_policy, Some(subnet))?;
        let firewall = firewall::compile(&policy, subnet)?;
        let guard = format!("{}-guard", self.project());
        let report = self
            .runner()?
            .podman(
                &[
                    "exec",
                    &guard,
                    "python3",
                    "/opt/dsh-guard/guard.py",
                    "--self-check",
                    firewall.document(),
                ],
                30,
            )
            .await
            .map_err(|_| {
                Error::new(
                    "isolation",
                    "The guard firewall self-check failed. Startup was rejected; enforcement is not verifiable.",
                )
            })?;
        let report: serde_json::Value = serde_json::from_slice(&report).map_err(|_| {
            Error::new(
                "isolation",
                "The guard returned a malformed self-check report. Startup was rejected.",
            )
        })?;
        if report["verified"] != true || report["digest"].as_str() != Some(firewall.digest()) {
            return Err(Error::new(
                "isolation",
                "The installed firewall rules do not match the desired policy. Startup was rejected.",
            ));
        }
        let network = self
            .runner()?
            .json(&["network", "inspect", &format!("{}-net", self.project())])
            .await?;
        if network[0]["ipv6_enabled"] != false
            || network[0]["labels"][compose::OWNER_LABEL] != self.settings.owner
            || network[0]["subnets"][0]["subnet"] != format!("10.89.{subnet}.0/24")
            || network[0]["subnets"][0]["gateway"] != format!("10.89.{subnet}.1")
        {
            return Err(Error::new(
                "isolation",
                "The desktop network has unsupported IPv6 or ownership settings.",
            ));
        }
        let routes = network[0]["routes"].as_array().ok_or_else(|| {
            Error::new(
                "isolation",
                "The compose provider did not install the required blackhole routes.",
            )
        })?;
        // Effective routes are re-derived from the desired policy and compared
        // to the canonical expected set: exact count, blackholes preserved,
        // and every allowed address routed through the selected gateway.
        let gateway = format!("10.89.{subnet}.1");
        let expected = compose::expected_routes(&policy, subnet);
        if routes.len() != expected.len() {
            return Err(Error::new(
                "isolation",
                "The desktop network contains unexpected routes. Startup was rejected.",
            ));
        }
        for required in &expected {
            let (destination, route) = required.split_once(',').expect("route");
            let installed = routes.iter().any(|r| r["destination"] == destination);
            let ok = if route == "blackhole" {
                installed
                    && routes.iter().any(|r| {
                        r["destination"] == destination
                            && (r["gateway"] == "blackhole"
                                || r["type"] == "blackhole"
                                || r["route_type"] == "blackhole")
                    })
            } else {
                routes
                    .iter()
                    .any(|r| r["destination"] == destination && r["gateway"] == *gateway)
            };
            if !ok {
                return Err(Error::new(
                    "isolation",
                    "The desktop network does not implement the required egress policy. Startup was rejected.",
                ));
            }
        }
        let volume = self
            .runner()?
            .json(&["volume", "inspect", &self.volume()])
            .await?;
        if volume[0]["Labels"][compose::OWNER_LABEL] != self.settings.owner {
            return Err(Error::new(
                "ownership",
                "The persistent volume is not owned by this desktop installation.",
            ));
        }
        Ok(())
    }
    pub async fn current_url(&self) -> Result<String> {
        let name = format!("{}-harness", self.project());
        let inspected = self.runner()?.json(&["inspect", &name]).await?;
        if inspected[0]["State"]["Running"] != true {
            return Err(Error::new(
                "container_stopped",
                "The sandbox stopped. Restart it to recover your session.",
            ));
        }
        if inspected[0]["State"]["Health"]["Status"] != "healthy" {
            return Err(Error::new(
                "health",
                "Waiting for the container healthcheck.",
            ));
        }
        let since = inspected[0]["State"]["StartedAt"].as_str().ok_or_else(|| {
            Error::new(
                "authentication",
                "Cannot identify the current container startup.",
            )
        })?;
        let logs = self
            .runner()?
            .podman(&["logs", "--since", since, &name], 30)
            .await?;
        let token = auth::token(&String::from_utf8_lossy(&logs))?;
        let port = self
            .port
            .ok_or_else(|| Error::new("port", "No UI port is selected."))?;
        if !auth::ready(port, &token).await? {
            return Err(Error::new(
                "authentication",
                "The sandbox is not authenticated and ready yet.",
            ));
        }
        Ok(auth::url(port, &token))
    }
    async fn wait_ready(&self) -> Result<String> {
        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline {
            if let Ok(url) = self.current_url().await {
                return Ok(url);
            }
            tokio::select! {
                _=self.cancel.cancelled()=>return Err(Error::new("cancelled", "Sandbox startup cancelled.")),
                _=tokio::time::sleep(Duration::from_millis(250))=>{}
            }
        }
        Err(Error::new(
            "readiness",
            "The sandbox did not become authenticated and ready. Check available memory, then restart.",
        ))
    }
    pub async fn check_updates(&mut self) -> Result<()> {
        let result = self.check_updates_inner().await;
        if let Some(runner) = &mut self.runner
            && runner.cancel.is_cancelled()
        {
            self.cancel = CancellationToken::new();
            runner.cancel = self.cancel.clone();
        }
        if let Err(error) = &result {
            self.status.update = "failed".into();
            self.status.failure = Some(error.clone());
        }
        if let Some(observer) = &self.observer {
            observer(&self.status);
        }
        result
    }
    async fn check_updates_inner(&mut self) -> Result<()> {
        let check = tokio::select! {
            result = updates::check(&self.updates, self.etag.as_deref(), platform()?, env!("CARGO_PKG_VERSION"), self.settings.highest_sequence) => result?,
            _ = self.cancel.cancelled() => return Err(Error::new("cancelled", "Container update check cancelled. The running release is unchanged.")),
        };
        match check {
            Check::Disabled => self.status.update = "unconfigured".into(),
            Check::Unchanged => {
                self.status.update = update_state(&self.settings).into();
            }
            Check::Available(release, etag) => {
                if release.sequence > self.settings.highest_sequence {
                    self.status.update = "downloading".into();
                    if let Some(observer) = &self.observer {
                        observer(&self.status);
                    }
                    let release = *release;
                    images::stage(self.runner()?, &self.store, &release, &self.settings).await?;
                    self.settings.highest_sequence = release.sequence;
                    self.settings.ready = Some(release);
                    self.store.save(&self.settings)?;
                    self.status.update = "ready".into();
                    self.store.cleanup(&self.settings)?;
                } else {
                    // A feed without ETags can return the already staged release
                    // again. It remains ready until an explicit safe restart.
                    self.status.update = update_state(&self.settings).into();
                }
                // Do not cache ETags until all service images have staged successfully.
                self.etag = etag;
            }
        }
        Ok(())
    }
    pub async fn restart(&mut self) -> Result<String> {
        self.stop().await?;
        self.start().await
    }
    pub fn background(&mut self, enabled: bool) -> Result<()> {
        self.settings.background = enabled;
        self.store.save(&self.settings)?;
        self.status.background = enabled;
        Ok(())
    }
    async fn assert_no_writers(&self) -> Result<()> {
        let writers = self
            .runner()?
            .json(&[
                "ps",
                "--filter",
                &format!("volume={}", self.volume()),
                "--format",
                "json",
            ])
            .await?;
        if !writers.as_array().is_some_and(Vec::is_empty) {
            return Err(Error::new(
                "volume_busy",
                "The session volume still has active writers. Stop them before updating.",
            ));
        }
        Ok(())
    }
    async fn export(&self, destination: &str) -> Result<()> {
        self.assert_no_writers().await?;
        self.runner()?
            .podman(
                &[
                    "volume",
                    "export",
                    "--output",
                    &self.store.data.join(destination).to_string_lossy(),
                    &self.volume(),
                ],
                600,
            )
            .await?;
        Ok(())
    }
    async fn restore(&self, backup: &str) -> Result<()> {
        self.assert_no_writers().await?;
        if self
            .runner()?
            .podman(&["volume", "exists", &self.volume()], 30)
            .await
            .is_ok()
        {
            let inspect = self
                .runner()?
                .json(&["volume", "inspect", &self.volume()])
                .await?;
            if inspect[0]["Labels"][compose::OWNER_LABEL] != self.settings.owner {
                return Err(Error::new(
                    "ownership",
                    "Cannot restore a volume without verified desktop ownership.",
                ));
            }
            self.runner()?
                .podman(&["volume", "rm", &self.volume()], 30)
                .await?;
        } else {
            self.runner()?.json(&["info", "--format", "json"]).await?;
        }
        self.runner()?
            .podman(
                &[
                    "volume",
                    "create",
                    // The sandbox image's dshuser owns its session directory.
                    // Podman volume exports omit the root directory metadata.
                    "--uid",
                    "10001",
                    "--gid",
                    "10001",
                    "--label",
                    &format!("{}={}", compose::OWNER_LABEL, self.settings.owner),
                    &self.volume(),
                ],
                30,
            )
            .await?;
        self.runner()?
            .podman(
                &[
                    "volume",
                    "import",
                    &self.volume(),
                    &self.store.data.join(backup).to_string_lossy(),
                ],
                600,
            )
            .await?;
        Ok(())
    }
    async fn activate(&mut self) -> Result<String> {
        let previous = self.settings.active.clone().expect("active release");
        let next = self.settings.ready.clone().expect("ready release");
        self.stop_owned().await?;
        let backup = format!("backup-{}.tar", uuid::Uuid::new_v4());
        let mut transaction = Transaction {
            previous,
            next,
            backup,
            state: "preparing".into(),
            backup_bytes: 0,
            backup_sha256: String::new(),
        };
        self.store.json("transaction.json", &transaction)?;
        self.export(&transaction.backup).await?;
        std::fs::File::open(self.store.data.join(&transaction.backup))
            .and_then(|f| f.sync_all())
            .map_err(Error::io)?;
        transaction.state = "backed_up".into();
        (transaction.backup_bytes, transaction.backup_sha256) =
            crate::manifest::file_checksum(&self.store.data.join(&transaction.backup))?;
        self.store.json("transaction.json", &transaction)?;
        match self.launch(&transaction.next).await {
            Ok(url) => {
                self.settings.previous = Some(transaction.previous);
                self.settings.active = Some(transaction.next);
                self.settings.ready = None;
                self.settings.failed_sequence = None;
                self.status.update = "current".into();
                self.status.failure = None;
                self.store.save(&self.settings)?;
                std::fs::remove_file(self.store.data.join("transaction.json"))
                    .map_err(Error::io)?;
                Ok(url)
            }
            Err(_activation) => {
                self.recover_transaction().await?;
                let previous = self.settings.active.clone().expect("restored release");
                let url = self.launch(&previous).await?;
                self.status.update = "rolled_back".into();
                Ok(url)
            }
        }
    }
    async fn recover_transaction(&mut self) -> Result<()> {
        let path = self.store.data.join("transaction.json");
        if !path.exists() {
            return Ok(());
        }
        self.transition(Phase::Recovering);
        let mut transaction: Transaction = serde_json::from_slice(
            &std::fs::read(&path).map_err(Error::io)?,
        )
        .map_err(|_| {
            Error::new(
                "recovery",
                "The recovery record is damaged. Preserve the volume and app data before repair.",
            )
        })?;
        if !transaction.backup.starts_with("backup-")
            || transaction.backup.contains('/')
            || transaction.backup.contains('\\')
        {
            return Err(Error::new(
                "recovery",
                "The recovery backup path is invalid.",
            ));
        }
        self.stop_owned().await?;
        if transaction.state == "backed_up" || transaction.state == "restoring" {
            transaction.previous.validate(
                platform()?,
                env!("CARGO_PKG_VERSION"),
                self.development,
            )?;
            let (bytes, hash) =
                crate::manifest::file_checksum(&self.store.data.join(&transaction.backup))?;
            if bytes == 0 || bytes != transaction.backup_bytes || hash != transaction.backup_sha256
            {
                return Err(Error::new(
                    "recovery",
                    "The session backup checksum does not match. The current data has been preserved; repair recovery before restarting.",
                ));
            }
            if transaction.state == "backed_up" {
                let failed = format!("failed-data-{}.tar", uuid::Uuid::new_v4());
                self.export(&failed).await?;
                std::fs::File::open(self.store.data.join(failed))
                    .and_then(|f| f.sync_all())
                    .map_err(Error::io)?;
                transaction.state = "restoring".into();
                self.store.json("transaction.json", &transaction)?;
            }
            self.restore(&transaction.backup).await?;
        } else if transaction.state != "preparing" {
            return Err(Error::new(
                "recovery",
                "The recovery phase is unsupported. Preserve the session volume before repair.",
            ));
        }
        let preparing = transaction.state == "preparing";
        self.settings.active = Some(transaction.previous);
        self.settings.ready = if preparing {
            Some(transaction.next.clone())
        } else {
            None
        };
        if !preparing {
            self.settings.failed_sequence = Some(transaction.next.sequence);
        }
        self.store.save(&self.settings)?;
        std::fs::remove_file(path).map_err(Error::io)?;
        Ok(())
    }
}
fn current_unix_nanos() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}
/// Preserve staged readiness across repeated metadata checks until activation.
pub fn update_state(settings: &Settings) -> &'static str {
    if settings.ready.is_some() {
        "ready"
    } else if settings.failed_sequence.is_some() {
        "rolled_back"
    } else {
        "current"
    }
}
/// Summarize one inspected Podman route as "<destination>,<effective>" where the
/// effective value is its gateway for routed entries, or its type for
/// blackhole/unreachable/prohibit entries.
fn route_signature(route: &serde_json::Value) -> Option<String> {
    let destination = route["destination"].as_str()?;
    if let Some(gateway) = route["gateway"].as_str() {
        return Some(format!("{destination},{gateway}"));
    }
    let kind = route["route_type"]
        .as_str()
        .or_else(|| route["type"].as_str())?;
    Some(format!("{destination},{kind}"))
}
/// True exactly when the inspected Podman routes implement `policy` through
/// the selected subnet gateway, with no missing, stale, wrong-gateway or
/// unexpected routes.
pub fn routes_match_policy(
    routes: &serde_json::Value,
    policy: &compose::NetworkPolicy,
    subnet_octet: u8,
) -> bool {
    let Some(actual) = routes.as_array() else {
        return false;
    };
    let expected: std::collections::BTreeSet<String> =
        compose::expected_routes(policy, subnet_octet)
            .into_iter()
            .collect();
    let actual: std::collections::BTreeSet<String> =
        actual.iter().filter_map(route_signature).collect();
    actual.len() == expected.len() && actual == expected
}
/// Reject CIDR overlap, including broad existing networks. Invalid CIDRs conservatively occupy space.
pub fn overlaps(cidr: &str, octet: u8) -> bool {
    let Some((ip, prefix)) = cidr.split_once('/') else {
        return true;
    };
    let Ok(ip) = ip.parse::<std::net::Ipv4Addr>() else {
        return !cidr.contains(':');
    };
    let Ok(prefix) = prefix.parse::<u32>() else {
        return true;
    };
    if prefix > 32 {
        return true;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    let candidate = u32::from(std::net::Ipv4Addr::new(10, 89, octet, 0));
    let smaller = prefix.min(24);
    let shared = if smaller == 0 {
        0
    } else {
        u32::MAX << (32 - smaller)
    };
    (u32::from(ip) & mask & shared) == (candidate & shared)
}

/// True when a pending update transaction (ready release, or a rolled-back
/// sequence) is in flight. Such transactions own the stored release and must
/// never be displaced by packaging decisions.
pub fn pending_transaction(settings: &Settings) -> bool {
    settings.ready.is_some() || settings.failed_sequence.is_some()
}
/// True when startup should read the packaged release manifest: a first start
/// adopts the packaged bundle unconditionally; a development build re-reads it
/// on every start unless a transaction is in flight. A production build never
/// re-reads it once a release is stored.
pub fn consult_packaged(active: Option<&Release>, development: bool, pending: bool) -> bool {
    active.is_none() || (development && !pending)
}
/// True when a production build can still launch the stored release itself.
/// A store left by a development build (for example localhost test images)
/// can never be rendered by an installed release: startup must then fall
/// back to the packaged bundle instead of failing against the stale one.
fn stored_release_is_launchable(active: Option<&Release>, platform: &str, version: &str) -> bool {
    active.is_none_or(|release| release.validate(platform, version, false).is_ok())
}
/// True when the packaged release differs from the stored active release.
/// The comparison uses deterministic JSON serialization; the release stores
/// its maps in sorted order.
pub fn changed_release(stored: Option<&Release>, packaged: &Release) -> bool {
    stored.is_none_or(|release| {
        serde_json::to_string(release).unwrap_or_else(|_| String::new())
            != serde_json::to_string(packaged).unwrap_or_default()
    })
}
#[cfg(test)]
mod tests {
    use super::{
        RecoveryKind, changed_release, consult_packaged, pending_transaction,
        stored_release_is_launchable,
    };
    use crate::{
        manifest::{Image, Release},
        storage::Settings,
    };
    use std::collections::BTreeMap;
    fn image(digest: u8) -> Image {
        Image {
            registry: format!(
                "ghcr.io/example/app@sha256:{}",
                digest.to_string().repeat(64)
            ),
            config_digest: format!("sha256:{}", digest.to_string().repeat(64)),
            archive: "app.tar".into(),
            bytes: 1,
            sha256: format!("{digest:02x}"),
        }
    }
    /// A release that satisfies every production validation rule.
    fn launchable_release(version: &str) -> Release {
        let mut candidate = release(version, 1);
        let image = candidate.images.get_mut("app").expect("app image");
        image.sha256 = "0".repeat(64);
        candidate
    }
    fn release(version: &str, sequence: u64) -> Release {
        Release {
            schema: 1,
            sequence,
            version: version.into(),
            desktop: ">=0.1.0".into(),
            platform: "linux/arm64".into(),
            compose: "services: {}\n".into(),
            compose_sha256: crate::manifest::hash(b"services: {}\n"),
            services: BTreeMap::from([("app".into(), "app".into())]),
            images: BTreeMap::from([("app".into(), image(1))]),
        }
    }
    #[test]
    fn first_start_always_adopts_the_packaged_release() {
        assert!(consult_packaged(None, false, false));
        assert!(consult_packaged(None, true, true));
    }
    #[test]
    fn production_keeps_the_stored_release_when_startup_consults_packaged() {
        let stored = release("1-0-0", 1);
        assert!(!consult_packaged(Some(&stored), false, false));
    }
    #[test]
    fn development_consults_packaged_on_every_start() {
        let stored = release("1-0-0", 1);
        assert!(consult_packaged(Some(&stored), true, false));
    }
    #[test]
    fn development_never_displaces_a_pending_update_transaction() {
        let stored = release("1-0-0", 1);
        assert!(!consult_packaged(Some(&stored), true, true));
    }
    #[test]
    fn a_changed_packaged_release_replaces_the_stored_one() {
        let stored = release("1-0-0", 1);
        let packaged = release("development", 2);
        let identical = release("1-0-0", 1);
        assert!(changed_release(Some(&stored), &packaged));
        assert!(!changed_release(Some(&stored), &identical));
        assert!(changed_release(None, &packaged));
    }
    #[test]
    fn a_stored_release_this_build_can_always_launch() {
        // Nothing stored is always relaunchable: the first start adopts.
        assert!(stored_release_is_launchable(None, "linux/arm64", "1.0.3"));
        // The packaged production release remains launchable, so production
        // startup keeps it instead of re-reading the packaged resources.
        let candidate = launchable_release("release-1");
        let result = candidate.validate("linux/arm64", "1.0.3", false);
        assert!(result.is_ok(), "fixture must validate: {:?}", result.err());
    }
    #[test]
    fn a_stored_development_release_is_unlaunchable_for_a_release_build() {
        // A dev-built store with localhost images can never launch under
        // release rules; startup must fall back to the packaged bundle.
        let mut stored = launchable_release("development");
        let image = stored.images.get_mut("app").expect("app image");
        image.registry = format!(
            "localhost/dsh-sandbox@sha256:{}",
            crate::manifest::hash(b"development")
        );
        assert!(!stored_release_is_launchable(
            Some(&stored),
            "linux/arm64",
            "1.0.3"
        ));
        // The same stored release stays fine for a development build.
        assert!(stored.validate("linux/arm64", "1.0.3", true).is_ok());
    }
    #[test]
    fn an_incompatible_stored_release_is_not_kept_by_a_release_build() {
        let mut stored = launchable_release("release-1");
        stored.desktop = ">=9.0.0".into();
        assert!(!stored_release_is_launchable(
            Some(&stored),
            "linux/arm64",
            "1.0.3"
        ));
    }
    #[test]
    fn update_transactions_take_priority_over_packaging() {
        assert!(!pending_transaction(&Settings::default()));
        let ready = Settings {
            ready: Some(release("development", 2)),
            ..Settings::default()
        };
        assert!(pending_transaction(&ready));
        let rolled_back = Settings {
            failed_sequence: Some(3),
            ..Settings::default()
        };
        assert!(pending_transaction(&rolled_back));
    }
    #[test]
    fn recovery_kinds_use_the_ui_camel_case_vocabulary() {
        // The setup window sends exactly these kind strings verbatim.
        for (kind, name) in [
            (RecoveryKind::PodmanInstall, "podmanInstall"),
            (RecoveryKind::HelperInstall, "helperInstall"),
            (RecoveryKind::StopMachine, "stopMachine"),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{name}\""));
            assert_eq!(
                serde_json::from_str::<RecoveryKind>(&format!("\"{name}\"")).unwrap(),
                kind
            );
        }
    }
}
