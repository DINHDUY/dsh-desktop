use sandbox_controller::{
    lifecycle::Controller,
    runtime::{
        Delivery, begin_machine_migration, complete_machine_migration, container_data_mount_path,
        first_existing, machine_name, machine_shares_home, pending_machine_migration,
        rollback_machine_migration, windows_guest_path,
    },
    storage::Store,
    updates::UpdateConfig,
};

#[test]
fn installation_candidates_pick_the_first_existing_prefix() {
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("podman");
    std::fs::write(&executable, b"").unwrap();
    let chosen = first_existing(
        &[
            directory.path().to_str().unwrap(),
            "/nonexistent-prefix/bin",
        ],
        "podman",
    );
    assert_eq!(chosen.as_deref(), Some(executable.as_path()));
    // Missing prefixes are skipped instead of failing the lookup.
    let missing = first_existing(
        &[
            "/definitely-not-a-real-prefix-1",
            "/definitely-not-a-real-prefix-2",
        ],
        "podman",
    );
    assert_eq!(missing, None);
}

#[test]
fn windows_drive_paths_translate_to_wsl_mounts() {
    assert_eq!(
        windows_guest_path(r"C:\Data\alice\Documents").unwrap(),
        "/mnt/c/Data/alice/Documents"
    );
    assert_eq!(
        windows_guest_path(r"\\?\D:\shared\data").unwrap(),
        "/mnt/d/shared/data"
    );
    assert!(windows_guest_path(r"\\server\share\data").is_err());
    assert!(windows_guest_path(r"C:\").is_err());
}

#[test]
fn controller_accepts_host_folder_mapping_on_supported_platforms() {
    let directory = if cfg!(target_os = "macos") {
        tempfile::tempdir_in(std::env::var_os("HOME").unwrap()).unwrap()
    } else {
        tempfile::tempdir().unwrap()
    };
    let data = directory.path().join("data");
    let cache = directory.path().join("cache");
    let store = Store::open(data, cache).unwrap();
    let mut controller = Controller::new(
        store,
        directory.path().join("resources"),
        Delivery::default(),
        UpdateConfig::default(),
        true,
    )
    .unwrap();
    let folder = directory.path().join("mapped");
    std::fs::create_dir(&folder).unwrap();

    controller
        .set_data_mount(Some(folder.to_str().unwrap()))
        .unwrap();
    assert!(controller.settings.data_mount.is_some());
}

#[test]
fn named_mounts_are_validated_persisted_and_independently_removed() {
    let directory = if cfg!(target_os = "macos") {
        tempfile::tempdir_in(std::env::var_os("HOME").unwrap()).unwrap()
    } else {
        tempfile::tempdir().unwrap()
    };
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
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    controller
        .set_data_mount(Some(first.to_str().unwrap()))
        .unwrap();
    controller
        .set_named_mount("projects", Some(first.to_str().unwrap()))
        .unwrap();
    controller
        .set_named_mount("archive", Some(second.to_str().unwrap()))
        .unwrap();
    controller.settings.applied_network = Some(controller.settings.network_policy.clone());
    controller.settings.applied_data_mount = controller.settings.data_mount.clone();
    controller.settings.applied_named_mounts = controller.settings.named_mounts.clone();
    controller.status.phase = sandbox_controller::lifecycle::Phase::Ready;
    assert_eq!(controller.store.settings().unwrap().named_mounts.len(), 2);
    assert_eq!(controller.settings.named_mounts[0].name, "archive");
    for name in ["", ".", "..", "../escape", "/data", "two words"] {
        assert!(
            controller
                .set_named_mount(name, Some(first.to_str().unwrap()))
                .is_err()
        );
    }
    let protected = controller.store.data.clone();
    assert!(
        controller
            .set_named_mount("unsafe", Some(protected.to_str().unwrap()))
            .is_err()
    );
    assert_eq!(controller.settings.named_mounts.len(), 2);
    controller
        .set_named_mount("projects", Some(second.to_str().unwrap()))
        .unwrap();
    assert!(controller.status.restart_required);
    assert_eq!(
        controller.settings.named_mounts[1].path,
        std::fs::canonicalize(&second).unwrap().to_str().unwrap()
    );
    controller.set_named_mount("archive", None).unwrap();
    assert!(controller.set_named_mount("archive", None).is_err());
    assert_eq!(controller.store.settings().unwrap().named_mounts.len(), 1);
    assert_eq!(
        controller.settings.data_mount.as_deref(),
        std::fs::canonicalize(first).unwrap().to_str()
    );
}

#[test]
fn legacy_settings_without_named_mounts_remain_compatible() {
    let settings = sandbox_controller::storage::Settings::default();
    let mut legacy = serde_json::to_value(settings).unwrap();
    let object = legacy.as_object_mut().unwrap();
    object.remove("named_mounts");
    object.remove("applied_named_mounts");
    let loaded: sandbox_controller::storage::Settings = serde_json::from_value(legacy).unwrap();
    assert!(loaded.named_mounts.is_empty());
    assert!(loaded.applied_named_mounts.is_empty());
}

#[test]
fn macos_mapping_refuses_paths_outside_the_home_share() {
    if cfg!(target_os = "macos") {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("mapped");
        std::fs::create_dir(&folder).unwrap();
        let error = container_data_mount_path(&folder).unwrap_err();
        assert_eq!(error.code, "data_mount_path");
        assert!(error.message.contains("inside your home directory"));
    }
}

#[test]
fn machine_migration_records_and_completes_the_session_backup() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(
        directory.path().join("data"),
        directory.path().join("cache"),
    )
    .unwrap();
    let owner = "test-owner";
    let old_name = machine_name(owner);
    store
        .json(
            "machine.json",
            &serde_json::json!({
                "name": old_name,
                "owner": owner,
                "state": "ready",
            }),
        )
        .unwrap();
    let checksum = sandbox_controller::manifest::hash(b"session backup");
    assert_eq!(
        begin_machine_migration(
            &store,
            owner,
            true,
            "machine-data-migration.tar",
            14,
            &checksum,
        )
        .unwrap(),
        old_name
    );
    let migration = pending_machine_migration(&store).unwrap().unwrap();
    assert_eq!(migration.backup, "machine-data-migration.tar");
    assert_eq!(migration.bytes, 14);
    assert_eq!(migration.sha256, checksum);
    assert!(machine_shares_home(&store).unwrap());

    complete_machine_migration(&store).unwrap();
    assert!(pending_machine_migration(&store).unwrap().is_none());
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(store.data.join("machine.json")).unwrap()).unwrap();
    assert_eq!(record["state"], "ready");
    assert_eq!(record["machines"].as_array().unwrap().len(), 2);

    begin_machine_migration(
        &store,
        owner,
        false,
        "machine-data-migration.tar",
        14,
        &checksum,
    )
    .unwrap();
    let migration = pending_machine_migration(&store).unwrap().unwrap();
    assert!(migration.from_shared_home);
    rollback_machine_migration(&store).unwrap();
    assert!(machine_shares_home(&store).unwrap());
}

#[test]
fn machine_migration_can_restore_the_previous_machine_record() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(
        directory.path().join("data"),
        directory.path().join("cache"),
    )
    .unwrap();
    let owner = "rollback-owner";
    let old_name = machine_name(owner);
    store
        .json(
            "machine.json",
            &serde_json::json!({
                "name": old_name,
                "owner": owner,
                "shared_home": false,
                "state": "ready",
            }),
        )
        .unwrap();
    let checksum = sandbox_controller::manifest::hash(b"session backup");
    begin_machine_migration(
        &store,
        owner,
        true,
        "machine-data-migration.tar",
        14,
        &checksum,
    )
    .unwrap();

    let migration = rollback_machine_migration(&store).unwrap().unwrap();
    assert_eq!(migration.from, old_name);
    assert!(!migration.from_shared_home);
    assert!(pending_machine_migration(&store).unwrap().is_none());
    assert!(!machine_shares_home(&store).unwrap());
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(store.data.join("machine.json")).unwrap()).unwrap();
    assert_eq!(record["name"], old_name);
    assert_eq!(record["state"], "ready");
}

#[test]
fn linux_data_mount_paths_remain_host_paths() {
    if cfg!(target_os = "linux") {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("mapped");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(
            container_data_mount_path(&folder).unwrap(),
            folder.to_str().unwrap()
        );
    }
}
