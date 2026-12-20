use sandbox_controller::runtime::first_existing;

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
