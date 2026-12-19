use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use sandbox_controller::{
    auth, compose,
    lifecycle::{overlaps, routes_match_policy},
    manifest::{self, Image, Release},
    storage::{Settings, Store},
    updates,
};
use std::collections::BTreeMap;

fn release() -> Release {
    let compose = include_str!("../../../resources/source-compose.yml").to_owned();
    Release {
        schema: 1,
        sequence: 2,
        version: "release-2".into(),
        desktop: ">=0.1.0, <0.2.0".into(),
        platform: "linux/arm64".into(),
        compose_sha256: manifest::hash(compose.as_bytes()),
        compose,
        services: BTreeMap::from([("harness".into(), "harness".into())]),
        images: BTreeMap::from([(
            "harness".into(),
            Image {
                registry: format!("ghcr.io/example/harness@sha256:{}", "1".repeat(64)),
                config_digest: format!("sha256:{}", "2".repeat(64)),
                archive: "harness.tar".into(),
                bytes: 4,
                sha256: manifest::hash(b"test"),
            },
        )]),
    }
}
fn architecture_releases() -> Vec<Release> {
    let mut other = release();
    other.platform = "linux/amd64".into();
    other.images.get_mut("harness").unwrap().config_digest = format!("sha256:{}", "3".repeat(64));
    vec![release(), other]
}
#[test]
fn manifest_rejects_wrong_architecture_incomplete_profiles_and_mutable_images() {
    let mut r = release();
    r.validate("linux/arm64", "0.1.0", false).unwrap();
    assert!(r.validate("linux/amd64", "0.1.0", false).is_err());
    assert!(r.validate("linux/arm64", "0.2.0", false).is_err());
    r.services.insert("extra".into(), "missing".into());
    assert!(r.validate("linux/arm64", "0.1.0", false).is_err());
    r.services.remove("extra");
    r.images.get_mut("harness").unwrap().registry = "ghcr.io/example/harness:latest".into();
    assert!(r.validate("linux/arm64", "0.1.0", false).is_err());
}
#[test]
fn archive_corruption_and_traversal_are_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("harness.tar");
    std::fs::write(&path, b"test").unwrap();
    let mut r = release();
    manifest::verify_archive(&path, &r.images["harness"]).unwrap();
    std::fs::write(&path, b"evil").unwrap();
    assert!(manifest::verify_archive(&path, &r.images["harness"]).is_err());
    r.images.get_mut("harness").unwrap().archive = "../harness.tar".into();
    assert!(r.validate("linux/arm64", "0.1.0", false).is_err());
}
#[test]
fn desktop_compose_preserves_restrictions_and_owns_resources() {
    let r = release();
    let generated = compose::prepare(
        &r,
        "test-owner",
        34567,
        219,
        &compose::NetworkPolicy::default(),
    )
    .unwrap();
    let actual: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    let original: serde_yaml_ng::Value = serde_yaml_ng::from_str(&r.compose).unwrap();
    let service = &actual["services"]["harness"];
    for key in [
        "cap_drop",
        "security_opt",
        "read_only",
        "tmpfs",
        "pids_limit",
        "mem_limit",
        "cpus",
        "healthcheck",
        "x-podman.no_hosts",
    ] {
        assert_eq!(service[key], original["services"]["harness"][key], "{key}");
    }
    assert!(service.get("build").is_none());
    assert!(service.get("environment").is_none());
    assert_eq!(service["ports"][0].as_str(), Some("127.0.0.1:34567:8080"));
    assert_eq!(service["pull_policy"].as_str(), Some("never"));
    assert!(service.get("restart").is_none());
    assert_eq!(
        actual["networks"]["default"]["name"].as_str(),
        Some("dsh-desktop-test-owner-net")
    );
    assert_eq!(
        actual["volumes"]["deepseek-harness-dev-data"]["name"].as_str(),
        Some("dsh-desktop-test-owner-data")
    );
    // With no user policy the rendered network keeps every source blackhole
    // restriction and appends nothing: there are no implicit exceptions.
    let rendered_routes = actual["networks"]["default"]["x-podman.routes"]
        .as_sequence()
        .unwrap();
    let source_routes = original["networks"]["default"]["x-podman.routes"]
        .as_sequence()
        .unwrap();
    assert_eq!(rendered_routes, source_routes);

    // An explicit user policy appends extra blackholes and single /32 gateway
    // exceptions in addition to the protected baseline.
    let policy = compose::NetworkPolicy {
        additional_blocks: vec!["172.20.0.0/16".into()],
        allowed_hosts: vec![compose::AllowedHost {
            address: "192.168.1.64/32".into(),
            label: Some("Printers".into()),
        }],
    };
    let generated = compose::prepare(&r, "test-owner", 34567, 219, &policy).unwrap();
    let actual: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    let rendered: Vec<Option<&str>> = actual["networks"]["default"]["x-podman.routes"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str())
        .collect();
    let expected = compose::expected_routes(&policy, 219);
    assert_eq!(
        rendered,
        expected
            .iter()
            .map(|r| Some(r.as_str()))
            .collect::<Vec<_>>()
    );
    assert!(rendered.ends_with(&[
        Some("172.20.0.0/16,blackhole"),
        Some("192.168.1.64/32,10.89.219.1")
    ]));
    let mut unsafe_release = r.clone();
    unsafe_release.compose = unsafe_release
        .compose
        .replace("read_only: true", "read_only: false");
    assert!(
        compose::prepare(
            &unsafe_release,
            "test-owner",
            34567,
            219,
            &compose::NetworkPolicy::default()
        )
        .is_err()
    );
    unsafe_release = r.clone();
    unsafe_release.compose = unsafe_release
        .compose
        .replace("cap_drop:", "privileged: true\n    cap_drop:");
    assert!(
        compose::prepare(
            &unsafe_release,
            "test-owner",
            34567,
            219,
            &compose::NetworkPolicy::default()
        )
        .is_err()
    );
    unsafe_release = r.clone();
    unsafe_release.compose = unsafe_release.compose.replace(
        "deepseek-harness-dev-data:/home/dshuser/data",
        "/run/podman/podman.sock:/run/podman/podman.sock",
    );
    assert!(
        compose::prepare(
            &unsafe_release,
            "test-owner",
            34567,
            219,
            &compose::NetworkPolicy::default()
        )
        .is_err()
    );
}
#[test]
fn tokens_use_the_latest_start_and_never_trust_log_addresses() {
    let logs = "dsh web: http://evil.example:9999/?token=old-start-token-123456789\ndsh web: http://10.89.219.2:8080/?token=current-start-token-123456789";
    let token = auth::token(logs).unwrap();
    assert_eq!(
        auth::url(12345, &token),
        "http://127.0.0.1:12345/?token=current-start-token-123456789"
    );
    assert!(auth::token("dsh web: http://localhost/?token=bad&cmd=evil").is_err());
    assert!(auth::same_origin(
        &"http://127.0.0.1:12345/path".parse().unwrap(),
        12345
    ));
    for url in [
        "http://localhost:12345/",
        "http://127.0.0.1:12346/",
        "https://127.0.0.1:12345/",
        "http://user@127.0.0.1:12345/",
        "file:///etc/passwd",
    ] {
        assert!(!auth::same_origin(&url.parse().unwrap(), 12345));
    }
}
#[test]
fn signed_channels_reject_forgery_downgrades_and_mixed_releases() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let public = STANDARD.encode(key.verifying_key().as_bytes());
    let encode = |channel: updates::Channel| {
        let payload = serde_json::to_vec(&channel).unwrap();
        let signature = key.sign(&payload);
        serde_json::to_vec(&updates::Envelope {
            payload: STANDARD.encode(payload),
            signature: STANDARD.encode(signature.to_bytes()),
        })
        .unwrap()
    };
    let bytes = encode(updates::Channel {
        schema: 1,
        sequence: 2,
        releases: architecture_releases(),
    });
    assert_eq!(
        updates::verify(&bytes, &public, "linux/arm64", "0.1.0", 1)
            .unwrap()
            .version,
        "release-2"
    );
    assert!(updates::verify(&bytes, &public, "linux/arm64", "0.1.0", 3).is_err());
    let mut envelope: updates::Envelope = serde_json::from_slice(&bytes).unwrap();
    envelope.payload = STANDARD.encode(b"{}");
    assert!(
        updates::verify(
            &serde_json::to_vec(&envelope).unwrap(),
            &public,
            "linux/arm64",
            "0.1.0",
            1
        )
        .is_err()
    );
    let bytes = encode(updates::Channel {
        schema: 1,
        sequence: 3,
        releases: architecture_releases(),
    });
    assert!(updates::verify(&bytes, &public, "linux/arm64", "0.1.0", 1).is_err());
    let mut mixed = architecture_releases();
    mixed[1].version = "other-release".into();
    let bytes = encode(updates::Channel {
        schema: 1,
        sequence: 2,
        releases: mixed,
    });
    assert!(updates::verify(&bytes, &public, "linux/arm64", "0.1.0", 1).is_err());
}
#[test]
fn settings_files_without_network_policy_migrate_to_secure_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let cache = directory.path().join("cache");
    std::fs::create_dir_all(&data).unwrap();
    // A 1.0.0-era settings file has no network-policy fields at all.
    std::fs::write(
        data.join("settings.json"),
        r#"{"owner":"test-owner","active":null,"previous":null,"ready":null,"highest_sequence":2,"failed_sequence":null,"update_hours":6,"cache_budget":12884901888,"background":false,"subnet":null}"#,
    )
    .unwrap();
    let store = Store::open(data.clone(), cache).unwrap();
    let settings = store.settings().unwrap();
    assert_eq!(settings.network_policy, compose::NetworkPolicy::default());
    // A persisted-but-unverified policy is never evidence of isolation.
    assert_eq!(settings.applied_network, None);
    assert_eq!(settings.owner, "test-owner");
    drop(store);
    // Re-saving writes the migrated fields, and unknown fields stay rejected.
    let store = Store::open(
        directory.path().join("data"),
        directory.path().join("cache"),
    )
    .unwrap();
    store.save(&store.settings().unwrap()).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("data/settings.json")).unwrap(),
    )
    .expect("settings stay JSON");
    assert_eq!(
        raw["network_policy"]["additional_blocks"],
        serde_json::json!([])
    );
    let tampered = serde_json::json!({
        "owner": "test-owner",
        "network_policy": { "additionalBlocks": [], "exceptions": [] },
    });
    assert!(serde_json::from_value::<Settings>(tampered).is_err());
}
#[test]
fn store_locks_instances_and_keeps_persistent_data_outside_cache_cleanup() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let cache = directory.path().join("cache");
    let store = Store::open(data.clone(), cache.clone()).unwrap();
    assert!(Store::open(data.clone(), cache.clone()).is_err());
    let mut settings = Settings {
        active: Some(release()),
        ..Settings::default()
    };
    store.save(&settings).unwrap();
    std::fs::write(data.join("session-backup.tar"), b"sessions").unwrap();
    let pinned = store.archive(settings.active.as_ref().unwrap(), "harness");
    std::fs::create_dir_all(pinned.parent().unwrap()).unwrap();
    std::fs::write(&pinned, b"test").unwrap();
    let disposable = cache.join("linux-arm64/unused");
    std::fs::create_dir_all(&disposable).unwrap();
    store.cleanup(&settings).unwrap();
    assert!(pinned.exists());
    assert!(!disposable.exists());
    assert!(data.join("session-backup.tar").exists());
    assert!(store.space(u64::MAX, 1).is_err());
    settings.background = true;
    store.save(&settings).unwrap();
    assert!(store.settings().unwrap().background);
    drop(store);
    assert!(Store::open(data, cache).is_ok());
}
#[test]
fn inspected_routes_must_exactly_match_the_rendered_egress_policy() {
    use serde_json::json;
    // Podman reports blackhole routes by type and gateway routes with route_type
    // "unicast" plus the next hop.
    let routes: Vec<serde_json::Value> = compose::BLOCKED
        .iter()
        .map(|route| {
            let (destination, kind) = route.split_once(',').unwrap();
            json!({ "destination": destination, "route_type": kind })
        })
        .collect();
    let policy = compose::NetworkPolicy::default();
    let compliant = json!(routes);
    assert!(routes_match_policy(&compliant, &policy, 219));
    // A policy entry missing from the live network keeps stale routes.
    {
        let policy = compose::NetworkPolicy {
            additional_blocks: vec!["172.20.0.0/16".into()],
            allowed_hosts: vec![],
        };
        let mut routes = routes.clone();
        routes.push(json!({
            "destination": "172.20.0.0/16",
            "route_type": "blackhole",
        }));
        assert!(routes_match_policy(&json!(routes), &policy, 219));
        // Remove one route: the network no longer implements the policy.
        routes.pop();
        assert!(!routes_match_policy(&json!(routes), &policy, 219));
        // An allowed host must point at the selected subnet's gateway.
        let policy = compose::NetworkPolicy {
            allowed_hosts: vec![compose::AllowedHost {
                address: "192.168.1.64/32".into(),
                label: None,
            }],
            ..compose::NetworkPolicy::default()
        };
        routes.push(json!({
            "destination": "192.168.1.64/32",
            "gateway": "10.89.210.1",
            "route_type": "unicast",
        }));
        assert!(routes_match_policy(&json!(routes), &policy, 210));
        routes.pop();
        routes.push(json!({
            "destination": "192.168.1.64/32",
            "gateway": "10.89.219.1",
            "route_type": "unicast",
        }));
        assert!(!routes_match_policy(&json!(routes), &policy, 210));
        policy
    };
    let mut extra = routes.clone();
    extra.push(json!({ "destination": "10.1.0.0/16", "route_type": "blackhole" }));
    assert!(!routes_match_policy(
        &json!(extra),
        &compose::NetworkPolicy::default(),
        219
    ));
    assert!(!routes_match_policy(&json!([]), &policy, 219));
    assert!(!routes_match_policy(&json!("routes"), &policy, 219));
}
#[test]
fn policy_validation_canonicalizes_bounds_and_rejects_bad_entries() {
    let ok = compose::validate_policy(
        &compose::NetworkPolicy {
            additional_blocks: vec!["172.31.7.0/24".into(), "172.31.7.0/24".into()],
            allowed_hosts: vec![
                compose::AllowedHost {
                    address: "192.168.42.7".into(),
                    label: Some(" Office printer ".into()),
                },
                compose::AllowedHost {
                    address: "192.168.42.7/32".into(),
                    label: None,
                },
            ],
        },
        Some(219),
    )
    .unwrap();
    // Canonical CIDRs, deduplicated; bare IPv4 becomes /32; labels trimmed.
    assert_eq!(ok.additional_blocks, vec!["172.31.7.0/24".to_owned()]);
    assert_eq!(ok.allowed_hosts.len(), 1);
    assert_eq!(ok.allowed_hosts[0].address, "192.168.42.7/32");
    assert_eq!(ok.allowed_hosts[0].label.as_deref(), Some("Office printer"));

    // Non-canonical CIDRs, host bits, bad prefixes and junk are rejected.
    for block in [
        "172.31.7.5/24",
        "172.31.7.0/33",
        "10.89.219.0/24",
        "10.89.0.0/16",
        "10.0.0.0/8",
        "0.0.0.0/0",
        "example.com",
        "192.168.1.0",
    ] {
        let bad = compose::NetworkPolicy {
            additional_blocks: vec![block.into()],
            ..compose::NetworkPolicy::default()
        };
        assert!(
            compose::validate_policy(&bad, Some(219)).is_err(),
            "{block}"
        );
    }
    // Only /32 host routes, only IPv4; hostnames are never addresses.
    for host in [
        "printer.local",
        "[2001:db8::1]",
        "192.168.42.7/24",
        "127.0.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "169.254.10.1",
        "100.70.1.1",
        "100.127.0.1",
        "10.89.219.5",
    ] {
        let bad = compose::NetworkPolicy {
            allowed_hosts: vec![compose::AllowedHost {
                address: host.into(),
                label: None,
            }],
            ..compose::NetworkPolicy::default()
        };
        assert!(compose::validate_policy(&bad, Some(219)).is_err(), "{host}");
    }
    // With no subnet selected, the whole app range stays off the allowlist.
    assert!(
        compose::validate_policy(
            &compose::NetworkPolicy {
                allowed_hosts: vec![compose::AllowedHost {
                    address: "10.89.220.5/32".into(),
                    label: None,
                }],
                ..compose::NetworkPolicy::default()
            },
            None
        )
        .is_err()
    );

    // Bounds stay small so a settings file cannot inflate the rendered compose.
    let many_blocks: Vec<String> = (0..(compose::ADDITIONAL_BLOCK_LIMIT + 1))
        .map(|i| format!("172.31.{i}.0/24"))
        .collect();
    assert!(
        compose::validate_policy(
            &compose::NetworkPolicy {
                additional_blocks: many_blocks,
                ..compose::NetworkPolicy::default()
            },
            Some(219)
        )
        .is_err()
    );
    let many_hosts: Vec<compose::AllowedHost> = (0..(compose::ALLOWED_HOST_LIMIT + 1))
        .map(|i| compose::AllowedHost {
            address: format!("192.168.{i}.1/32"),
            label: None,
        })
        .collect();
    assert!(
        compose::validate_policy(
            &compose::NetworkPolicy {
                allowed_hosts: many_hosts,
                ..compose::NetworkPolicy::default()
            },
            Some(219)
        )
        .is_err()
    );
    let long_label = "x".repeat(compose::LABEL_LIMIT + 1);
    let bad = compose::NetworkPolicy {
        allowed_hosts: vec![compose::AllowedHost {
            address: "192.168.1.9/32".into(),
            label: Some(long_label),
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());

    // Unknown settings fields never slip through.
    let raw: serde_json::Value = serde_json::from_str(
        r#"{"additional_blocks": [], "allowed_hosts": [], "exceptions": ["10.0.0.1/32"]}"#,
    )
    .unwrap();
    assert!(serde_json::from_value::<compose::NetworkPolicy>(raw).is_err());
}
#[test]
fn default_policy_renders_only_the_protected_baseline() {
    // Regression guard for the removed hard-coded LAN/tailnet exceptions: the
    // default policy must render exactly the compiled baseline, nothing else.
    let rendered = compose::expected_routes(&compose::NetworkPolicy::default(), 219);
    assert_eq!(
        rendered,
        compose::BLOCKED
            .iter()
            .map(|route| (*route).to_owned())
            .collect::<Vec<String>>()
    );
    for route in &rendered {
        assert!(route.ends_with(",blackhole"), "{route}");
    }
}
#[test]
fn subnets_reject_broad_and_narrow_overlaps() {
    assert!(overlaps("10.0.0.0/8", 219));
    assert!(overlaps("10.89.219.128/25", 219));
    assert!(overlaps("0.0.0.0/0", 219));
    assert!(!overlaps("10.89.218.0/24", 219));
    assert!(!overlaps("172.18.0.0/16", 219));
    assert!(overlaps("invalid", 219));
}
#[test]
fn cache_budget_counts_shared_images_once_across_releases() {
    let previous = release();
    let settings = Settings {
        active: Some(previous.clone()),
        previous: Some(previous.clone()),
        ..Settings::default()
    };
    let mut next = previous.clone();
    next.sequence += 1;
    next.version = "release-3".into();
    assert_eq!(sandbox_controller::images::budget(&next, &settings), (4, 4));
    next.images.get_mut("harness").unwrap().config_digest = format!("sha256:{}", "3".repeat(64));
    assert_eq!(sandbox_controller::images::budget(&next, &settings), (4, 8));
}

#[test]
fn repeated_update_checks_preserve_staged_readiness_until_activation() {
    let mut settings = Settings {
        active: Some(release()),
        highest_sequence: 2,
        ..Settings::default()
    };
    assert_eq!(
        sandbox_controller::lifecycle::update_state(&settings),
        "current"
    );
    settings.failed_sequence = Some(2);
    assert_eq!(
        sandbox_controller::lifecycle::update_state(&settings),
        "rolled_back"
    );
    settings.ready = Some(release());
    assert_eq!(
        sandbox_controller::lifecycle::update_state(&settings),
        "ready"
    );
    settings.active = settings.ready.take();
    settings.failed_sequence = None;
    assert_eq!(
        sandbox_controller::lifecycle::update_state(&settings),
        "current"
    );
}
