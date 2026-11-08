use sandbox_controller::{
    manifest,
    tools::{self, Bundle, File},
};
use std::collections::BTreeMap;

fn archive(path: &std::path::Path, link: bool, engine: bool) -> String {
    let bytes = b"standalone provider";
    let mut bundle = Bundle {
        schema: 1,
        platform: tools::platform(),
        podman: None,
        provider: "bin/podman-compose".into(),
        files: BTreeMap::from([(
            "bin/podman-compose".into(),
            File {
                bytes: bytes.len() as u64,
                sha256: manifest::hash(bytes),
                executable: true,
            },
        )]),
    };
    if engine {
        bundle.podman = Some("bin/podman".into());
        for name in ["bin/podman", "bin/crun"] {
            bundle.files.insert(
                name.into(),
                File {
                    bytes: bytes.len() as u64,
                    sha256: manifest::hash(bytes),
                    executable: true,
                },
            );
        }
    }
    let mut builder = tar::Builder::new(std::fs::File::create(path).unwrap());
    let metadata = serde_json::to_vec(&bundle).unwrap();
    for (name, content) in std::iter::once(("bundle.json", metadata.as_slice())).chain(
        bundle
            .files
            .keys()
            .map(|name| (name.as_str(), bytes.as_slice())),
    ) {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o700);
        header.set_cksum();
        builder.append_data(&mut header, name, content).unwrap();
    }
    if link {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o700);
        header.set_link_name("../../outside").unwrap();
        header.set_cksum();
        builder.append_data(&mut header, "escape", &[][..]).unwrap();
    }
    builder.finish().unwrap();
    manifest::file_checksum(path).unwrap().1
}
#[test]
fn private_tools_verify_before_install_and_reject_modified_files() {
    let root = tempfile::tempdir().unwrap();
    let tar = root.path().join("tools.tar");
    let checksum = archive(&tar, false, false);
    let destination = root.path().join("private");
    assert!(tools::install(&tar, &"0".repeat(64), &destination).is_err());
    assert!(!destination.exists());
    let (podman, provider) = tools::install(&tar, &checksum, &destination).unwrap();
    assert!(podman.is_none());
    assert_eq!(std::fs::read(&provider).unwrap(), b"standalone provider");
    tools::install(&tar, &checksum, &destination).unwrap();
    std::fs::remove_file(&tar).unwrap();
    tools::installed(&checksum, &destination).unwrap();
    std::fs::write(provider, b"modified").unwrap();
    assert!(tools::installed(&checksum, &destination).is_err());
}
#[test]
fn runtime_archive_links_never_escape_the_private_install() {
    let root = tempfile::tempdir().unwrap();
    let tar = root.path().join("tools.tar");
    let checksum = archive(&tar, true, false);
    let destination = root.path().join("private");
    assert!(tools::install(&tar, &checksum, &destination).is_err());
    assert!(!destination.join(checksum).exists());
    assert!(!root.path().join("outside").exists());
}
#[test]
fn private_engine_helpers_are_selected_only_in_app_scoped_commands() {
    let root = tempfile::tempdir().unwrap();
    let tar = root.path().join("tools.tar");
    let checksum = archive(&tar, false, true);
    let (podman, provider) = tools::install(&tar, &checksum, &root.path().join("private")).unwrap();
    let podman = podman.unwrap();
    let config = tools::configuration(&podman).unwrap();
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("helper_binaries_dir") && text.contains("runtime = \"crun\""));
    let runner = sandbox_controller::process::Runner {
        podman,
        provider,
        connection: None,
        cancel: tokio_util::sync::CancellationToken::new(),
    };
    let command = runner.command();
    let explicit = command
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == "CONTAINERS_CONF_OVERRIDE")
        .unwrap()
        .1
        .unwrap();
    assert_eq!(explicit, config.as_os_str());
    assert!(tools::configuration(&root.path().join("other/podman")).is_none());
}

#[test]
fn packaged_helpers_install_offline_and_reject_corrupt_checksums() {
    let root = tempfile::tempdir().unwrap();
    let resources = root.path().join("resources");
    let destination = root.path().join("private");
    assert!(tools::bundled(&resources, &destination).unwrap().is_none());
    std::fs::create_dir_all(resources.join("tools")).unwrap();
    let name = format!("tools-{}.tar", tools::platform().replace('/', "-"));
    let path = resources.join("tools").join(&name);
    let checksum = archive(&path, false, false);
    let checksum_path = resources.join("tools").join(format!("{name}.sha256"));
    std::fs::write(&checksum_path, "0".repeat(64)).unwrap();
    assert!(tools::bundled(&resources, &destination).is_err());
    assert!(!destination.exists());
    std::fs::write(checksum_path, format!("{checksum}\n")).unwrap();
    let (podman, provider) = tools::bundled(&resources, &destination).unwrap().unwrap();
    assert!(podman.is_none());
    assert_eq!(std::fs::read(provider).unwrap(), b"standalone provider");
}
