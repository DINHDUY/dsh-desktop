//! Real Podman acceptance test. Its guard removes only UUID-labelled resources on every exit.
use sandbox_controller::{
    compose,
    error::{Error, Result},
    lifecycle::{Controller, routes_match_policy},
    manifest::{self, Release},
    process::Runner,
    runtime::Delivery,
    storage::Store,
    updates::UpdateConfig,
};
use std::{io::Read, path::PathBuf, process::Command};
use tokio_util::sync::CancellationToken;

struct Cleanup {
    runner: Runner,
    owner: String,
    images: Vec<String>,
}
impl Cleanup {
    fn command(&self, args: &[&str]) {
        let mut command = Command::new(&self.runner.podman);
        if let Some(connection) = &self.runner.connection {
            command.args(["--connection", connection]);
        }
        let _ = command.args(args).output();
    }
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        let mut command = Command::new(&self.runner.podman);
        if let Some(connection) = &self.runner.connection {
            command.args(["--connection", connection]);
        }
        if let Ok(output) = command
            .args([
                "ps",
                "--all",
                "--filter",
                &format!("label=io.deepseek.desktop.owner={}", self.owner),
                "--format",
                "{{.ID}}",
            ])
            .output()
        {
            for id in String::from_utf8_lossy(&output.stdout).lines() {
                self.command(&["rm", "--force", id]);
            }
        }
        for kind in ["network", "volume"] {
            let suffix = if kind == "network" { "net" } else { "data" };
            self.command(&[kind, "rm", &format!("dsh-desktop-{}-{suffix}", self.owner)]);
        }
        for image in self.images.iter().rev() {
            self.command(&["image", "rm", "--force", image]);
        }
    }
}
fn session_in_archive(path: &std::path::Path) -> Result<String> {
    let mut archive = tar::Archive::new(std::fs::File::open(path).map_err(Error::io)?);
    for entry in archive.entries().map_err(Error::io)? {
        let mut entry = entry.map_err(Error::io)?;
        if entry
            .path()
            .map_err(Error::io)?
            .file_name()
            .is_some_and(|n| n == "desktop-test")
        {
            let mut contents = String::new();
            entry.read_to_string(&mut contents).map_err(Error::io)?;
            return Ok(contents);
        }
    }
    Err(Error::new(
        "test",
        "Persistent session was absent from the data archive",
    ))
}
fn check(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::new("test", message))
    }
}

async fn check_session_directory_writable(runner: &Runner, name: &str) -> Result<()> {
    runner
        .podman(
            &[
                "exec",
                name,
                "node",
                "-e",
                "const fs=require('fs');const p=fs.mkdtempSync('/home/dshuser/data/permission-test-');fs.rmdirSync(p)",
            ],
            30,
        )
        .await?;
    Ok(())
}

async fn scenario(
    controller: &mut Controller,
    guard: &mut Cleanup,
    folders: &std::path::Path,
) -> Result<()> {
    let runner = guard.runner.clone();
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/releases/manifest.json");
    let mut release: Release =
        serde_json::from_slice(&std::fs::read(source).map_err(Error::io)?)
            .map_err(|_| Error::invalid("Prepare packaged test resources first."))?;
    let image_id = release.services["harness"].clone();
    let original = release.images[&image_id].config_digest.clone();
    let containerfile = controller.store.data.join("Containerfile");
    std::fs::write(
        &containerfile,
        format!(
            "FROM {original}\nLABEL io.deepseek.desktop.test={}\n",
            guard.owner
        ),
    )
    .map_err(Error::io)?;
    let tag = format!("localhost/dsh-desktop-test:{}", guard.owner);
    guard.images.push(tag.clone());
    runner
        .podman(
            &[
                "build",
                "--pull=never",
                "--network=none",
                "--file",
                &containerfile.to_string_lossy(),
                "--tag",
                &tag,
                &controller.store.data.to_string_lossy(),
            ],
            120,
        )
        .await?;
    let inspect = runner.json(&["image", "inspect", &tag]).await?;
    let config = format!(
        "sha256:{}",
        inspect[0]["Id"]
            .as_str()
            .ok_or_else(|| Error::invalid("Missing test image ID."))?
            .trim_start_matches("sha256:")
    );
    let resource = controller.resources.join(&release.version);
    std::fs::create_dir_all(&resource).map_err(Error::io)?;
    let image = release.images.get_mut(&image_id).expect("mapped image");
    image.config_digest = config.clone();
    let archive = resource.join(&image.archive);
    runner
        .podman(
            &[
                "save",
                "--format",
                "oci-archive",
                "--output",
                &archive.to_string_lossy(),
                &config,
            ],
            600,
        )
        .await?;
    image.bytes = std::fs::metadata(&archive).map_err(Error::io)?.len();
    image.sha256 = manifest::hash(&std::fs::read(&archive).map_err(Error::io)?);
    // Desktop compatibility tracks the controller's own version range.
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    let (major, minor) = (
        parts.next().unwrap_or("1"),
        parts.next().unwrap_or("0").parse::<u32>().unwrap_or(0),
    );
    release.desktop = format!(">={major}.{minor}.0, <{major}.{}.0", minor + 1);
    std::fs::write(
        controller.resources.join("manifest.json"),
        serde_json::to_vec(&release).expect("serializable release"),
    )
    .map_err(Error::io)?;
    runner.podman(&["image", "rm", &tag], 30).await?;
    guard.images.push(config.clone());
    let occupied = std::net::TcpListener::bind(("127.0.0.1", 8080)).ok();
    let first = controller.start().await?;
    check(
        first.starts_with("http://127.0.0.1:"),
        "UI did not use loopback",
    )?;
    if occupied.is_some() {
        check(
            controller.port != Some(8080),
            "Port conflict was not resolved",
        )?;
    }
    sandbox_controller::images::stage(&runner, &controller.store, &release, &controller.settings)
        .await?;
    check(
        controller.store.archive(&release, &image_id).is_file(),
        "Verified local images could not stage recovery archives without registry access",
    )?;
    check(
        controller.current_url().await? == first,
        "Staging disturbed the running session",
    )?;
    let unauth = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("HTTP client")
        .get(format!(
            "http://127.0.0.1:{}/",
            controller.port.expect("ready port")
        ))
        .send()
        .await
        .map_err(|_| Error::new("test", "Cannot probe unauthenticated UI"))?;
    check(
        unauth.status() == reqwest::StatusCode::UNAUTHORIZED,
        "Unauthenticated UI was admitted",
    )?;
    let name = format!("dsh-desktop-{}-harness", guard.owner);
    let uid = runner.podman(&["exec", &name, "id", "-u"], 30).await?;
    let gid = runner.podman(&["exec", &name, "id", "-g"], 30).await?;
    check(
        uid == b"10001\n" && gid == b"10001\n",
        "The harness session-volume ownership contract changed",
    )?;
    runner.podman(&["exec",&name,"node","-e","require('fs').writeFileSync('/home/dshuser/data/desktop-test','persistent-session')"],30).await?;
    let second = controller.restart().await?;
    check(first != second, "Restart did not refresh the startup token")?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "Restart lost persistent data",
    )?;
    // The live network implements the secure default: protected baseline only.
    let network = format!("dsh-desktop-{}-net", guard.owner);
    let octet = controller.settings.subnet.expect("selected subnet");
    let inspected = runner.json(&["network", "inspect", &network]).await?;
    check(
        routes_match_policy(
            &inspected[0]["routes"],
            &compose::NetworkPolicy::default(),
            octet,
        ),
        "The started network did not implement the secure default policy",
    )?;
    // A settings edit validates and persists without touching the running
    // network, and surfaces restart-required until an explicit restart.
    let test_host = compose::AllowedEndpoint {
        address: "192.168.127.10/32".into(),
        protocol: compose::Protocol::Tcp,
        ports: vec![443],
        label: Some("test-host".into()),
    };
    controller.set_network_policy(compose::NetworkPolicy {
        allowed_endpoints: vec![test_host.clone()],
        ..compose::NetworkPolicy::default()
    })?;
    check(
        controller.status.restart_required,
        "A policy edit did not request a restart",
    )?;
    let inspected = runner.json(&["network", "inspect", &network]).await?;
    check(
        !routes_match_policy(
            &inspected[0]["routes"],
            &controller.settings.network_policy,
            octet,
        ),
        "A settings edit mutated the active network before restart",
    )?;
    controller.restart().await?;
    let inspected = runner.json(&["network", "inspect", &network]).await?;
    check(
        routes_match_policy(
            &inspected[0]["routes"],
            &controller.settings.network_policy,
            octet,
        ),
        "Restart did not apply the requested exception route",
    )?;
    check(
        !controller.status.restart_required,
        "Verified application did not clear restart-required",
    )?;
    // Resetting restores the secure default after another explicit restart.
    controller.set_network_policy(compose::NetworkPolicy::default())?;
    check(
        controller.status.restart_required,
        "Resetting to defaults did not request a restart",
    )?;
    controller.restart().await?;
    let inspected = runner.json(&["network", "inspect", &network]).await?;
    check(
        routes_match_policy(
            &inspected[0]["routes"],
            &compose::NetworkPolicy::default(),
            octet,
        ),
        "Reset did not restore the secure default policy",
    )?;
    check(
        !controller.status.restart_required,
        "Verified reset did not clear restart-required",
    )?;
    controller.stop().await?;
    // Simulate a migration crash after a consistent backup, with modified data retained for recovery.
    let backup = "backup-test.tar";
    let volume = format!("dsh-desktop-{}-data", guard.owner);
    runner
        .podman(
            &[
                "volume",
                "export",
                "--output",
                &controller.store.data.join(backup).to_string_lossy(),
                &volume,
            ],
            120,
        )
        .await?;
    let (backup_bytes, backup_sha256) =
        manifest::file_checksum(&controller.store.data.join(backup))?;
    controller.start().await?;
    runner
        .podman(
            &[
                "exec",
                &name,
                "node",
                "-e",
                "require('fs').writeFileSync('/home/dshuser/data/desktop-test','migrated-session')",
            ],
            30,
        )
        .await?;
    controller.stop().await?;
    controller.store.json(
        "transaction.json",
        &serde_json::json!({"previous":release,"next":release,"backup":backup,"state":"backed_up","backup_bytes":backup_bytes,"backup_sha256":"0".repeat(64)}),
    )?;
    check(
        controller.start().await.is_err(),
        "A corrupted session backup was accepted",
    )?;
    let preserved = controller.store.data.join("preserved.tar");
    runner
        .podman(
            &[
                "volume",
                "export",
                "--output",
                &preserved.to_string_lossy(),
                &volume,
            ],
            120,
        )
        .await?;
    check(
        session_in_archive(&preserved)? == "migrated-session",
        "Rejected recovery disturbed the current data",
    )?;
    controller.store.json(
        "transaction.json",
        &serde_json::json!({"previous":release,"next":release,"backup":backup,"state":"backed_up","backup_bytes":backup_bytes,"backup_sha256":backup_sha256}),
    )?;
    controller.start().await?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "Recovery lost persistent data",
    )?;
    check_session_directory_writable(&runner, &name).await?;
    check(
        !controller.store.data.join("transaction.json").exists(),
        "Recovery journal was not finalized",
    )?;
    controller.stop().await?;
    // A real new image modifies the session then exits; activation must restore data before old images.
    let failed_tag = format!("localhost/dsh-desktop-failed:{}", guard.owner);
    guard.images.push(failed_tag.clone());
    std::fs::write(&containerfile, format!("FROM {config}\nENTRYPOINT [\"node\",\"-e\",\"require('fs').writeFileSync('/home/dshuser/data/desktop-test','failed-migration');process.exit(1)\"]\n")).map_err(Error::io)?;
    runner
        .podman(
            &[
                "build",
                "--pull=never",
                "--network=none",
                "--file",
                &containerfile.to_string_lossy(),
                "--tag",
                &failed_tag,
                &controller.store.data.to_string_lossy(),
            ],
            120,
        )
        .await?;
    let inspect = runner.json(&["image", "inspect", &failed_tag]).await?;
    let mut failed = release.clone();
    failed.version = "activation-failure".into();
    failed.sequence = release.sequence + 1;
    let image = failed.images.get_mut(&image_id).expect("failed image");
    image.config_digest = format!(
        "sha256:{}",
        inspect[0]["Id"]
            .as_str()
            .expect("image ID")
            .trim_start_matches("sha256:")
    );
    guard.images.push(image.config_digest.clone());
    let archive = controller
        .resources
        .join(&failed.version)
        .join(&image.archive);
    std::fs::create_dir_all(archive.parent().expect("archive directory")).map_err(Error::io)?;
    runner
        .podman(
            &[
                "save",
                "--format",
                "oci-archive",
                "--output",
                &archive.to_string_lossy(),
                &image.config_digest,
            ],
            600,
        )
        .await?;
    (image.bytes, image.sha256) = manifest::file_checksum(&archive)?;
    controller.settings.ready = Some(failed.clone());
    controller.settings.highest_sequence = failed.sequence;
    controller.store.save(&controller.settings)?;
    controller.start().await?;
    check(
        controller
            .settings
            .active
            .as_ref()
            .is_some_and(|r| r.sequence == release.sequence)
            && controller.settings.ready.is_none()
            && controller.settings.failed_sequence == Some(failed.sequence)
            && controller.status.update == "rolled_back",
        "Failed activation did not restore release state",
    )?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "Image rollback did not restore matching session data",
    )?;
    check_session_directory_writable(&runner, &name).await?;
    let mut retained_migration = false;
    for entry in std::fs::read_dir(&controller.store.data).map_err(Error::io)? {
        let path = entry.map_err(Error::io)?.path();
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("failed-data-"))
            && session_in_archive(&path)? == "failed-migration"
        {
            retained_migration = true;
        }
    }
    check(
        retained_migration,
        "Failed migration data was not retained for recovery",
    )?;
    controller.stop().await?;
    let loss_backup = "backup-volume-loss.tar";
    runner
        .podman(
            &[
                "volume",
                "export",
                "--output",
                &controller.store.data.join(loss_backup).to_string_lossy(),
                &volume,
            ],
            120,
        )
        .await?;
    let (loss_bytes, loss_sha256) =
        manifest::file_checksum(&controller.store.data.join(loss_backup))?;
    runner.podman(&["volume", "rm", &volume], 30).await?;
    let missing = controller.start().await;
    check(
        missing.is_err_and(|error| error.code == "session_volume_missing"),
        "Missing sessions were silently replaced with an empty volume",
    )?;
    check(
        runner
            .podman(&["volume", "exists", &volume], 30)
            .await
            .is_err(),
        "Missing-volume refusal still created an empty replacement",
    )?;
    controller.store.json("transaction.json", &serde_json::json!({"previous":release,"next":failed,"backup":loss_backup,"state":"restoring","backup_bytes":loss_bytes,"backup_sha256":loss_sha256}))?;
    controller.start().await?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "An interrupted restore with a missing volume did not recover sessions",
    )?;
    check_session_directory_writable(&runner, &name).await?;
    controller.stop().await?;
    let mut retry = release.clone();
    retry.sequence = failed.sequence + 1;
    retry.version = "preparation-retry".into();
    controller.settings.highest_sequence = retry.sequence;
    controller.store.save(&controller.settings)?;
    controller.store.json("transaction.json", &serde_json::json!({"previous":release,"next":retry,"backup":"backup-incomplete.tar","state":"preparing","backup_bytes":0,"backup_sha256":""}))?;
    controller.start().await?;
    check(
        controller
            .settings
            .active
            .as_ref()
            .is_some_and(|r| r.sequence == retry.sequence)
            && controller.settings.failed_sequence.is_none()
            && controller.status.update == "current",
        "Interrupted backup preparation permanently blocked a usable update",
    )?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "Retrying backup preparation lost sessions",
    )?;
    controller.stop().await?;

    let first_folder = folders.join("first folder");
    let second_folder = folders.join("second folder");
    for (folder, contents) in [(&first_folder, "first"), (&second_folder, "second")] {
        std::fs::create_dir(folder).map_err(Error::io)?;
        std::fs::write(folder.join("marker"), contents).map_err(Error::io)?;
    }
    let first_path = first_folder
        .to_str()
        .ok_or_else(|| Error::new("test", "First test folder path is not UTF-8"))?;
    let second_path = second_folder
        .to_str()
        .ok_or_else(|| Error::new("test", "Second test folder path is not UTF-8"))?;
    controller.set_data_mount(Some(first_path))?;
    controller.set_named_mount("projects", Some(first_path))?;
    controller.set_named_mount("archive", Some(second_path))?;
    if cfg!(target_os = "macos") {
        // The explicitly selected test VM must already share the user's home.
        // This isolated record avoids migrating or stopping a shared machine.
        controller
            .store
            .json("machine.json", &serde_json::json!({"shared_home": true}))?;
    }
    controller.start().await?;
    let marker = runner
        .podman(&["exec", &name, "cat", "/data/marker"], 30)
        .await?;
    check(
        marker == b"first",
        "The first host folder was not mounted at /data",
    )?;
    check(
        runner
            .podman(&["exec", &name, "cat", "/mnt/projects/marker"], 30)
            .await?
            == b"first"
            && runner
                .podman(&["exec", &name, "cat", "/mnt/archive/marker"], 30)
                .await?
                == b"second",
        "Additional host folders were not mounted at their named destinations",
    )?;
    controller.set_data_mount(Some(second_path))?;
    controller.set_named_mount("projects", Some(second_path))?;
    controller.set_named_mount("archive", None)?;
    check(
        controller.status.restart_required,
        "Changing the host folder did not request a restart",
    )?;
    let marker = runner
        .podman(&["exec", &name, "cat", "/data/marker"], 30)
        .await?;
    check(
        marker == b"first",
        "Saving the folder changed the running mount before restart",
    )?;
    check(
        runner
            .podman(&["exec", &name, "cat", "/mnt/projects/marker"], 30)
            .await?
            == b"first"
            && runner
                .podman(&["exec", &name, "cat", "/mnt/archive/marker"], 30)
                .await?
                == b"second",
        "Saving additional folders changed the running mounts",
    )?;
    controller.restart().await?;
    let marker = runner
        .podman(&["exec", &name, "cat", "/data/marker"], 30)
        .await?;
    check(
        marker == b"second",
        "Restart did not mount the replacement folder at /data",
    )?;
    check(
        runner
            .podman(&["exec", &name, "cat", "/mnt/projects/marker"], 30)
            .await?
            == b"second",
        "Restart did not apply the replacement named mount",
    )?;
    runner
        .podman(
            &[
                "exec",
                &name,
                "node",
                "-e",
                "if(require('fs').existsSync('/mnt/archive/marker'))process.exit(1)",
            ],
            30,
        )
        .await?;
    check(
        !controller.status.restart_required,
        "Verified folder change still requires a restart",
    )?;
    runner
        .podman(
            &[
                "exec",
                &name,
                "node",
                "-e",
                "require('fs').writeFileSync('/data/container-write','written')",
            ],
            30,
        )
        .await?;
    check(
        std::fs::read(second_folder.join("container-write")).map_err(Error::io)? == b"written"
            && !first_folder.join("container-write").exists(),
        "Container writes did not reach only the replacement host folder",
    )?;
    let read = runner
        .podman(
            &["exec", &name, "cat", "/home/dshuser/data/desktop-test"],
            30,
        )
        .await?;
    check(
        read == b"persistent-session",
        "Changing the host folder lost persistent sessions",
    )?;
    controller.stop().await?;
    Ok(())
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires prepared harness archive and a real supported Podman connection"]
async fn imports_archives_authenticates_and_preserves_sessions_on_restart_and_recovery() {
    let directory = tempfile::tempdir().unwrap();
    let folders = if cfg!(target_os = "macos") {
        tempfile::tempdir_in(
            std::env::var_os("HOME").expect("HOME is required for macOS host-share tests"),
        )
        .expect("create shared test folders inside HOME")
    } else {
        tempfile::tempdir().unwrap()
    };
    let mut runner = Runner {
        podman: std::env::var_os("DSH_TEST_PODMAN")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| "podman".into()),
        provider: std::env::var_os("DSH_TEST_PROVIDER")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| "podman-compose".into()),
        connection: std::env::var("DSH_TEST_CONNECTION")
            .ok()
            .filter(|value| !value.is_empty()),
        cancel: CancellationToken::new(),
    };
    if let Some(archive) = std::env::var_os("DSH_TEST_TOOLS_ARCHIVE").filter(|v| !v.is_empty()) {
        let archive = PathBuf::from(archive);
        let checksum = manifest::file_checksum(&archive).unwrap().1;
        runner.provider = sandbox_controller::tools::install(
            &archive,
            &checksum,
            &directory.path().join("tools"),
        )
        .unwrap()
        .1;
    }
    let store = Store::open(
        directory.path().join("data"),
        directory.path().join("cache"),
    )
    .unwrap();
    let mut controller = Controller::new(
        store,
        directory.path().join("resources"),
        Delivery::default(),
        UpdateConfig::default(),
        true,
    )
    .unwrap();
    controller.runner = Some(runner.clone());
    let mut guard = Cleanup {
        runner,
        owner: controller.settings.owner.clone(),
        images: Vec::new(),
    };
    let result = scenario(&mut controller, &mut guard, folders.path()).await;
    drop(guard);
    drop(controller);
    drop(folders);
    drop(directory);
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|e| e.to_string()).unwrap_or_default()
    );
}
