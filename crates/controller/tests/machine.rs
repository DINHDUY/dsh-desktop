use sandbox_controller::runtime::machine_name;

#[test]
fn machine_names_fit_podman_length_and_name_limits() {
    for owner in [
        "e631fe6740eb4a1abb4e9faf78c1c51c",
        "00000000000000000000000000000000",
        "ffffffffffffffffffffffffffffffff",
    ] {
        let name = machine_name(owner);
        // Podman rejects machine names longer than 30 characters.
        assert!(
            name.len() <= 30,
            "{name} exceeds the Podman machine name limit"
        );
        assert_eq!(name, machine_name(owner), "{name} is not deterministic");
        assert!(
            name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "{name} is not a valid machine name"
        );
    }
    assert_ne!(
        machine_name("e631fe6740eb4a1abb4e9faf78c1c51c"),
        machine_name("f631fe6740eb4a1abb4e9faf78c1c51c"),
        "different owners must not share a machine name"
    );
}
