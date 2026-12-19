use crate::{
    auth, compose,
    error::{Error, Result},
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
#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub phase: Phase,
    pub failure: Option<Error>,
    pub update: String,
    pub release: Option<String>,
    pub background: bool,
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
        })
    }
    fn transition(&mut self, phase: Phase) {
        // A desired policy that differs from the verified applied policy only
        // demands an explicit restart once the sandbox is ready.
        self.status.restart_required = phase == Phase::Ready
            && self.settings.applied_network.as_ref() != Some(&self.settings.network_policy);
        self.status.phase = phase;
        if let Some(observer) = &self.observer {
            observer(&self.status);
        }
    }
    pub async fn start(&mut self) -> Result<String> {
        if self.status.phase == Phase::Ready {
            return self.current_url().await;
        }
        self.status.failure = None;
        let result = self.start_inner().await;
        if let Err(error) = &result {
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
        self.recover_transaction().await?;
        if self.settings.active.is_none() {
            let bytes = std::fs::read(self.resources.join("manifest.json")).map_err(|_|Error::new("bundle_missing", "This build has no packaged image release. Prepare release resources and rebuild the installer."))?;
            let release: Release = serde_json::from_slice(&bytes)
                .map_err(|_| Error::invalid("The installed image manifest is invalid."))?;
            release.validate(platform()?, env!("CARGO_PKG_VERSION"), self.development)?;
            self.settings.highest_sequence = self.settings.highest_sequence.max(release.sequence);
            self.settings.active = Some(release);
            self.store.save(&self.settings)?;
        }
        if self.settings.ready.is_some() {
            return self.activate().await;
        }
        let release = self.settings.active.clone().expect("active release");
        self.launch(&release).await
    }
    async fn launch(&mut self, release: &Release) -> Result<String> {
        release.validate(platform()?, env!("CARGO_PKG_VERSION"), self.development)?;
        self.transition(Phase::Importing);
        images::ensure(
            self.runner()?,
            &self.store,
            &self.resources,
            release,
            &self.settings.owner,
        )
        .await?;
        self.stop_owned().await?;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 8080))
            .or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0)))
            .map_err(Error::io)?;
        let port = listener.local_addr().map_err(Error::io)?.port();
        let subnet = self.select_subnet().await?;
        let policy = compose::validate_policy(&self.settings.network_policy, Some(subnet))?;
        let rendered = compose::prepare(release, &self.settings.owner, port, subnet, &policy)?;
        let path = self.store.data.join("compose.yml");
        atomic(&path, rendered.as_bytes())?;
        self.reconcile_network(subnet, &policy).await?;
        self.prepare_volume().await?;
        self.port = Some(port);
        self.transition(Phase::Starting);
        // Podman's forwarding process cannot inherit this listener. A bind race fails startup safely.
        drop(listener);
        self.runner()?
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
        self.verify_isolation(release).await?;
        // Only a verified launch records the policy as applied; a failed
        // startup keeps the desired policy pending and the sessions intact.
        if self.settings.applied_network.as_ref() != Some(&policy) {
            self.settings.applied_network = Some(policy);
            self.store.save(&self.settings)?;
        }
        let url = self.wait_ready().await?;
        self.transition(Phase::Ready);
        self.status.release = Some(release.version.clone());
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
        list.as_array()
            .ok_or_else(|| Error::new("runtime_response", "Cannot enumerate owned containers."))?
            .iter()
            .map(|v| {
                v["Id"]
                    .as_str()
                    .or_else(|| v["ID"].as_str())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        Error::new("runtime_response", "Cannot identify an owned container.")
                    })
            })
            .collect()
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
        for (service, image) in &release.services {
            let name = format!("{}-{service}", self.project());
            let inspected = self.runner()?.json(&["inspect", &name]).await?;
            let c = &inspected[0];
            let host = &c["HostConfig"];
            let checks = [
                (
                    "ownership",
                    c["Config"]["Labels"][compose::OWNER_LABEL] == self.settings.owner,
                ),
                ("read-only filesystem", host["ReadonlyRootfs"] == true),
                ("privileged mode", host["Privileged"] == false),
                (
                    "memory limit",
                    host["Memory"].as_u64() == Some(4 * 1024 * 1024 * 1024),
                ),
                (
                    "CPU limit",
                    host["NanoCpus"].as_u64() == Some(2_000_000_000),
                ),
                ("process limit", host["PidsLimit"].as_u64() == Some(256)),
                (
                    "additional capabilities",
                    host["CapAdd"].as_array().is_none_or(Vec::is_empty),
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
            let process_status = self
                .runner()?
                .podman(&["exec", &name, "cat", "/proc/self/status"], 30)
                .await?;
            let process_status = String::from_utf8_lossy(&process_status);
            for field in ["CapInh:", "CapPrm:", "CapEff:", "CapBnd:", "CapAmb:"] {
                if !process_status.lines().any(|line| {
                    line.strip_prefix(field)
                        .is_some_and(|v| v.trim() == "0000000000000000")
                }) {
                    return Err(Error::new(
                        "isolation",
                        "The effective container capabilities are not empty. Startup was rejected.",
                    ));
                }
            }
            if !security.iter().any(|v| {
                v.as_str()
                    .is_some_and(|s| s == "no-new-privileges" || s == "no-new-privileges=true")
            }) {
                return Err(Error::new(
                    "isolation",
                    "Privilege escalation protection is missing.",
                ));
            }
            if service == "harness" {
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
            }
            let mounts = c["Mounts"]
                .as_array()
                .ok_or_else(|| Error::new("isolation", "Cannot inspect container mounts."))?;
            if mounts.iter().any(|m| {
                m["Type"] == "bind"
                    || m["Type"] == "volume"
                        && (m["Name"] != self.volume() || m["Destination"] != "/home/dshuser/data")
            }) {
                return Err(Error::new(
                    "isolation",
                    "The container has an unexpected persistent or host mount.",
                ));
            }
        }
        let network = self
            .runner()?
            .json(&["network", "inspect", &format!("{}-net", self.project())])
            .await?;
        if network[0]["ipv6_enabled"] != false
            || network[0]["labels"][compose::OWNER_LABEL] != self.settings.owner
            || network[0]["subnets"][0]["subnet"]
                != format!(
                    "10.89.{}.0/24",
                    self.settings.subnet.expect("selected subnet")
                )
            || network[0]["subnets"][0]["gateway"]
                != format!("10.89.{}.1", self.settings.subnet.expect("selected subnet"))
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
        // and every allowed host routed through the selected gateway.
        let policy = compose::validate_policy(&self.settings.network_policy, self.settings.subnet)?;
        let subnet = self.settings.subnet.expect("selected subnet");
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
