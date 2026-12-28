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
    // The guard is a distinct image with its own digest; it never serves the
    // product UI itself.
    Release {
        schema: 1,
        sequence: 2,
        version: "release-2".into(),
        desktop: ">=0.1.0, <0.2.0".into(),
        platform: "linux/arm64".into(),
        compose_sha256: manifest::hash(compose.as_bytes()),
        compose,
        services: BTreeMap::from([
            ("guard".into(), "guard".into()),
            ("harness".into(), "harness".into()),
        ]),
        images: BTreeMap::from([
            (
                "guard".into(),
                Image {
                    registry: format!("ghcr.io/example/guard@sha256:{}", "7".repeat(64)),
                    config_digest: format!("sha256:{}", "7".repeat(64)),
                    archive: "guard.tar".into(),
                    bytes: 3,
                    sha256: manifest::hash(b"guard"),
                },
            ),
            (
                "harness".into(),
                Image {
                    registry: format!("ghcr.io/example/harness@sha256:{}", "1".repeat(64)),
                    config_digest: format!("sha256:{}", "2".repeat(64)),
                    archive: "harness.tar".into(),
                    bytes: 4,
                    sha256: manifest::hash(b"test"),
                },
            ),
        ]),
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
        None,
        &[],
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
    // The harness shares the guard namespace: no publication, no attachment.
    assert!(service.get("ports").is_none());
    assert_eq!(service["network_mode"].as_str(), Some("service:guard"));
    assert_eq!(service["pull_policy"].as_str(), Some("never"));
    assert!(service.get("restart").is_none());
    // The guard owns the loopback publication and the policy command.
    let guard = &actual["services"]["guard"];
    assert_eq!(guard["ports"][0].as_str(), Some("127.0.0.1:34567:8080"));
    assert_eq!(guard["cap_add"][0].as_str(), Some("NET_ADMIN"));
    assert!(guard.get("network_mode").is_none());
    assert_eq!(
        guard["container_name"].as_str(),
        Some("dsh-desktop-test-owner-guard")
    );
    let command: Vec<&str> = guard["command"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|part| part.as_str().unwrap())
        .collect();
    assert_eq!(command[0], "python3");
    assert_eq!(command[1], "/opt/dsh-guard/guard.py");
    // The policy document is the last argv element and names no labels.
    let document = command.last().copied().unwrap_or_default();
    let doc: serde_json::Value = serde_json::from_str(document).unwrap();
    assert_eq!(
        doc["version"].as_u64(),
        Some(sandbox_controller::firewall::GUARD_POLICY_VERSION as u64)
    );
    assert_eq!(
        doc["uiPort"].as_u64(),
        Some(sandbox_controller::firewall::PRODUCT_UI_PORT as u64)
    );
    // The guard healthcheck is the digest self-check on the same document.
    let check: Vec<&str> = guard["healthcheck"]["test"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|part| part.as_str().unwrap())
        .collect();
    assert_eq!(check[0], "CMD");
    assert_eq!(check[1], "python3");
    assert_eq!(check[2], "/opt/dsh-guard/guard.py");
    assert_eq!(check[3], "--self-check");
    assert_eq!(check[4], document);
    assert_eq!(guard["healthcheck"]["retries"].as_u64(), Some(24));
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
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.64/32".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![443],
            label: Some("Printers".into()),
        }],
        cgnat_endpoints: vec![],
    };
    let generated = compose::prepare(&r, "test-owner", 34567, 219, &policy, None, &[]).unwrap();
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
            &compose::NetworkPolicy::default(),
            None,
            &[],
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
            &compose::NetworkPolicy::default(),
            None,
            &[],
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
            &compose::NetworkPolicy::default(),
            None,
            &[],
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
            ..compose::NetworkPolicy::default()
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
        // An allowed endpoint address must point at the selected subnet's
        // gateway; the port scope lives in the guard firewall, not here.
        let policy = compose::NetworkPolicy {
            allowed_endpoints: vec![compose::AllowedEndpoint {
                address: "192.168.1.64/32".into(),
                protocol: compose::Protocol::Tcp,
                ports: vec![443],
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
            allowed_endpoints: vec![
                compose::AllowedEndpoint {
                    address: "192.168.42.7".into(),
                    protocol: compose::Protocol::Tcp,
                    ports: vec![8443, 443],
                    label: Some(" Office printer ".into()),
                },
                compose::AllowedEndpoint {
                    address: "192.168.42.7/32".into(),
                    protocol: compose::Protocol::Tcp,
                    ports: vec![443, 8443],
                    label: None,
                },
                // A same-address, different-protocol entry is a distinct tuple.
                compose::AllowedEndpoint {
                    address: "192.168.42.7".into(),
                    protocol: compose::Protocol::Udp,
                    ports: vec![443],
                    label: None,
                },
            ],
            cgnat_endpoints: vec![],
        },
        Some(219),
    )
    .unwrap();
    // Canonical CIDRs deduplicated; bare IPv4 becomes /32; labels trimmed;
    // ports sorted; identical address/protocol/port tuples collapse to one.
    assert_eq!(ok.additional_blocks, vec!["172.31.7.0/24".to_owned()]);
    assert_eq!(ok.allowed_endpoints.len(), 2);
    assert_eq!(ok.allowed_endpoints[0].address, "192.168.42.7/32");
    assert_eq!(ok.allowed_endpoints[0].ports, vec![443, 8443]);
    assert_eq!(
        ok.allowed_endpoints[0].label.as_deref(),
        Some("Office printer")
    );
    assert_eq!(ok.allowed_endpoints[1].protocol, compose::Protocol::Udp);
    assert_eq!(ok.allowed_endpoints[1].ports, vec![443]);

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
    let endpoint = |address: &str| compose::AllowedEndpoint {
        address: address.into(),
        protocol: compose::Protocol::Tcp,
        ports: vec![443],
        label: None,
    };
    for host in [
        "printer.local",
        "[2001:db8::1]",
        "192.168.42.7/24",
        "127.0.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "169.254.10.1",
        "8.8.8.8",
        "100.70.1.1",
        "100.127.0.1",
        "10.89.219.5",
    ] {
        let bad = compose::NetworkPolicy {
            allowed_endpoints: vec![endpoint(host)],
            ..compose::NetworkPolicy::default()
        };
        assert!(compose::validate_policy(&bad, Some(219)).is_err(), "{host}");
    }
    // Exact ports only: an empty port list and oversized lists are refused.
    let bad = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.9".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![],
            label: None,
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    let many_ports: Vec<u16> = (1..=(compose::PORTS_PER_ENDPOINT_LIMIT as u16 + 1)).collect();
    let bad = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.9".into(),
            protocol: compose::Protocol::Tcp,
            ports: many_ports,
            label: None,
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    // Port 0 is not a service.
    let bad = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.9".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![0, 443],
            label: None,
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    // With no subnet selected, the whole app range stays off the exceptions.
    assert!(
        compose::validate_policy(
            &compose::NetworkPolicy {
                allowed_endpoints: vec![compose::AllowedEndpoint {
                    address: "10.89.220.5/32".into(),
                    protocol: compose::Protocol::Tcp,
                    ports: vec![443],
                    label: None,
                }],
                ..compose::NetworkPolicy::default()
            },
            None
        )
        .is_err()
    );

    // Bounds stay small so a settings file cannot inflate the ruleset.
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
    let many_endpoints: Vec<compose::AllowedEndpoint> = (0..(compose::ENDPOINT_LIMIT + 1))
        .map(|i| compose::AllowedEndpoint {
            address: format!("192.168.{i}.1/32"),
            protocol: compose::Protocol::Tcp,
            ports: vec![443],
            label: None,
        })
        .collect();
    assert!(
        compose::validate_policy(
            &compose::NetworkPolicy {
                allowed_endpoints: many_endpoints,
                ..compose::NetworkPolicy::default()
            },
            Some(219)
        )
        .is_err()
    );
    let long_label = "x".repeat(compose::LABEL_LIMIT + 1);
    let bad = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.9/32".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![443],
            label: Some(long_label),
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());

    // Unknown settings fields never slip through.
    let raw: serde_json::Value = serde_json::from_str(
        r#"{"additional_blocks": [], "allowed_endpoints": [], "exceptions": ["10.0.0.1/32"]}"#,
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
    // guard is 3 bytes and harness 4 bytes: one coherent release is 7 bytes,
    // and no identity is shared yet.
    assert_eq!(sandbox_controller::images::budget(&next, &settings), (7, 7));
    next.images.get_mut("harness").unwrap().config_digest = format!("sha256:{}", "3".repeat(64));
    // The refreshed harness adds a distinct digest; the guard is shared once.
    assert_eq!(
        sandbox_controller::images::budget(&next, &settings),
        (7, 11)
    );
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

#[test]
fn data_mount_renders_one_bind_and_refuses_dangerous_paths() {
    let r = release();
    let dir = tempfile::tempdir().unwrap();
    let generated = compose::prepare(
        &r,
        "test-owner",
        34567,
        219,
        &compose::NetworkPolicy::default(),
        Some(dir.path().to_str().unwrap()),
        &[],
    )
    .unwrap();
    let actual: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    let volumes = actual["services"]["harness"]["volumes"]
        .as_sequence()
        .unwrap();
    // The session volume is always kept; the user's folder is appended at /data.
    assert_eq!(volumes.len(), 2);
    assert_eq!(
        volumes[0].as_str(),
        Some("deepseek-harness-dev-data:/home/dshuser/data")
    );
    let mount = volumes[1].as_mapping().unwrap();
    assert_eq!(mount["type"].as_str(), Some("bind"));
    assert_eq!(mount["source"].as_str(), Some(dir.path().to_str().unwrap()));
    assert_eq!(mount["target"].as_str(), Some("/data"));
    assert_eq!(mount["read_only"].as_bool(), Some(false));
    // Without a mount the compose stays exactly as the source defines it.
    let plain = compose::prepare(
        &r,
        "test-owner",
        34567,
        219,
        &compose::NetworkPolicy::default(),
        None,
        &[],
    )
    .unwrap();
    let volumes = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&plain).unwrap()["services"]["harness"]["volumes"]
        .as_sequence()
        .unwrap()
        .clone();
    assert_eq!(volumes.len(), 1);

    let protected = vec![dir.path().join("data").clone()];
    // Relative paths, missing folders and the filesystem root are refused.
    assert!(compose::validate_data_mount("relative", &protected).is_err());
    assert!(compose::validate_data_mount("/definitely/missing/9f3a", &protected).is_err());
    assert!(compose::validate_data_mount("/", &protected).is_err());
    // Application data folders can never shadow the installation itself.
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    assert!(
        compose::validate_data_mount(&dir.path().join("data").to_string_lossy(), &protected)
            .is_err()
    );
    let special_path = "/tmp/folder:with-colon'quote";
    let generated = compose::prepare(
        &r,
        "test-owner",
        34567,
        219,
        &compose::NetworkPolicy::default(),
        Some(special_path),
        &[],
    )
    .unwrap();
    let generated: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    assert_eq!(
        generated["services"]["harness"]["volumes"][1]["source"].as_str(),
        Some(special_path)
    );
    // A valid existing directory canonicalizes successfully.
    assert!(compose::validate_data_mount(&dir.path().to_string_lossy(), &protected).is_ok());
}

#[test]
fn named_mounts_render_only_under_mnt_and_reject_duplicate_or_unsafe_names() {
    use compose::NamedMount;
    let mounts = vec![
        NamedMount {
            name: "projects".into(),
            path: "/tmp/projects".into(),
        },
        NamedMount {
            name: "archive".into(),
            path: "/tmp/archive".into(),
        },
    ];
    let generated = compose::prepare(
        &release(),
        "test-owner",
        34567,
        219,
        &compose::NetworkPolicy::default(),
        Some("/tmp/legacy"),
        &mounts,
    )
    .unwrap();
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    let volumes = doc["services"]["harness"]["volumes"].as_sequence().unwrap();
    assert_eq!(volumes.len(), 4);
    assert_eq!(volumes[1]["target"].as_str(), Some("/data"));
    assert_eq!(volumes[2]["source"].as_str(), Some("/tmp/projects"));
    assert_eq!(volumes[2]["target"].as_str(), Some("/mnt/projects"));
    assert_eq!(volumes[3]["target"].as_str(), Some("/mnt/archive"));
    assert_eq!(volumes[3]["read_only"].as_bool(), Some(false));
    assert!(doc["services"]["guard"].get("volumes").is_none());
    for name in ["..", "../data", "/home", "x/y", "white space"] {
        assert!(
            compose::validate_named_mounts(&[NamedMount {
                name: name.into(),
                path: "/tmp/x".into()
            }])
            .is_err()
        );
    }
    assert!(compose::validate_named_mounts(&[mounts[0].clone(), mounts[0].clone()]).is_err());
    assert!(
        compose::validate_named_mounts(&vec![mounts[0].clone(); compose::NAMED_MOUNT_LIMIT + 1])
            .is_err()
    );
}

#[test]
fn log_redaction_never_carries_startup_tokens() {
    use sandbox_controller::lifecycle::{LogLine, redact};
    assert_eq!(
        redact("dsh web: http://127.0.0.1:8080/?token=supersecret123_ab-CD ready"),
        "dsh web: http://127.0.0.1:8080/?token=[redacted] ready"
    );
    assert_eq!(redact("plain line, no secrets"), "plain line, no secrets");
    // Multiple occurrences in one line are all redacted.
    assert_eq!(
        redact("a token=aaaabbbbccccdddd token=eeeeffffgggg hhhh"),
        "a token=[redacted] token=[redacted] hhhh"
    );
    let line = LogLine {
        source: "container",
        line: redact("token=zzzz1234567890abcd"),
    };
    assert_eq!(line.line, "token=[redacted]");
}

#[test]
fn cgnat_endpoints_route_one_specific_override_per_address() {
    let r = release();
    let policy = compose::validate_policy(
        &compose::NetworkPolicy {
            cgnat_endpoints: vec![
                compose::AllowedEndpoint {
                    address: "100.68.97.86".into(),
                    protocol: compose::Protocol::Tcp,
                    ports: vec![443],
                    label: Some("Model host".into()),
                },
                compose::AllowedEndpoint {
                    address: "100.68.97.86/32".into(),
                    protocol: compose::Protocol::Udp,
                    ports: vec![443],
                    label: None,
                },
            ],
            ..compose::NetworkPolicy::default()
        },
        Some(219),
    )
    .unwrap();
    // Canonicalized addresses, protocol-scoped entries preserved separately.
    assert_eq!(policy.cgnat_endpoints.len(), 2);
    assert_eq!(policy.cgnat_endpoints[0].address, "100.68.97.86/32");
    // The protected /10 blackhole survives; the firewall restricts the /32
    // route to the listed services, and the route override stays per address.
    let generated = compose::prepare(&r, "test-owner", 34567, 219, &policy, None, &[]).unwrap();
    let actual: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated).unwrap();
    let routes: Vec<String> = actual["networks"]["default"]["x-podman.routes"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|route| route.as_str().unwrap().to_owned())
        .collect();
    assert!(routes.contains(&"100.64.0.0/10,blackhole".to_owned()));
    assert_eq!(
        routes.last().map(String::as_str),
        Some("100.68.97.86/32,10.89.219.1")
    );
    // One address, two protocols: a single /32 route override, not two.
    assert_eq!(
        routes
            .iter()
            .filter(|route| route.starts_with("100.68.97.86/32"))
            .count(),
        1
    );
    let inspected = serde_json::json!([
        { "routes": routes.iter().map(|route| {
            let (destination, gateway) = route.split_once(',').unwrap();
            serde_json::json!({ "destination": destination, "gateway": gateway })
        }).collect::<Vec<_>>() }
    ]);
    assert!(routes_match_policy(&inspected[0]["routes"], &policy, 219));
}

#[test]
fn cgnat_endpoint_list_stays_bounded_and_channel_separated() {
    let endpoint = |address: &str| compose::AllowedEndpoint {
        address: address.into(),
        protocol: compose::Protocol::Tcp,
        ports: vec![443],
        label: None,
    };
    // A CGNAT address may never re-enter the ordinary allowlist.
    let bad = compose::NetworkPolicy {
        allowed_endpoints: vec![endpoint("100.68.97.86/32")],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    // The shared channel only accepts CGNAT addresses.
    let bad = compose::NetworkPolicy {
        cgnat_endpoints: vec![endpoint("192.168.1.9/32")],
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    // The bound is enforced.
    let too_many: Vec<compose::AllowedEndpoint> = (0..(compose::CGNAT_ENDPOINT_LIMIT + 1))
        .map(|i| endpoint(&format!("100.68.97.{i}/32")))
        .collect();
    let bad = compose::NetworkPolicy {
        cgnat_endpoints: too_many,
        ..compose::NetworkPolicy::default()
    };
    assert!(compose::validate_policy(&bad, Some(219)).is_err());
    // Exactly at the bound passes.
    let at_bound: Vec<compose::AllowedEndpoint> = (0..compose::CGNAT_ENDPOINT_LIMIT)
        .map(|i| endpoint(&format!("100.68.97.{i}/32")))
        .collect();
    let ok = compose::validate_policy(
        &compose::NetworkPolicy {
            cgnat_endpoints: at_bound,
            ..compose::NetworkPolicy::default()
        },
        Some(219),
    )
    .unwrap();
    assert_eq!(ok.cgnat_endpoints.len(), compose::CGNAT_ENDPOINT_LIMIT);
}

#[test]
fn firewall_document_is_canonical_ordering_and_strict() {
    use sandbox_controller::firewall;
    // Two input orders must compile to the exact same document and digest.
    let first = compose::validate_policy(
        &compose::NetworkPolicy {
            additional_blocks: vec!["172.20.0.0/16".into()],
            allowed_endpoints: vec![
                compose::AllowedEndpoint {
                    address: "192.168.1.50".into(),
                    protocol: compose::Protocol::Tcp,
                    ports: vec![443, 8443],
                    label: Some("UI only".into()),
                },
                compose::AllowedEndpoint {
                    address: "10.1.2.3".into(),
                    protocol: compose::Protocol::Udp,
                    ports: vec![53],
                    label: None,
                },
            ],
            cgnat_endpoints: vec![],
        },
        Some(219),
    )
    .unwrap();
    // The same validated content in a different list order. Ports arrive
    // sorted because validate_policy canonicalizes them before compilation.
    let second = compose::NetworkPolicy {
        additional_blocks: vec!["172.20.0.0/16".into()],
        allowed_endpoints: vec![
            compose::AllowedEndpoint {
                address: "10.1.2.3".into(),
                protocol: compose::Protocol::Udp,
                ports: vec![53],
                label: None,
            },
            compose::AllowedEndpoint {
                address: "192.168.1.50".into(),
                protocol: compose::Protocol::Tcp,
                ports: vec![443, 8443],
                label: Some("Other label".into()),
            },
        ],
        cgnat_endpoints: vec![],
    };
    let a = firewall::compile(&first, 219).unwrap();
    let b = firewall::compile(&second, 219).unwrap();
    assert_eq!(a.digest(), b.digest());
    assert_eq!(a.document(), b.document());
    let doc: serde_json::Value = serde_json::from_str(a.document()).unwrap();
    // Canonical JSON: sorted keys, sorted/deduplicated blocks, endpoint
    // records carry only address, ports and protocol — never labels.
    assert_eq!(a.digest(), manifest::hash(a.document().as_bytes()));
    assert_eq!(
        doc["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|entry| entry.as_object().unwrap().keys().cloned())
            .collect::<std::collections::BTreeSet<_>>(),
        [
            "address".to_owned(),
            "ports".to_owned(),
            "protocol".to_owned()
        ]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
    );
    let blocks: Vec<&str> = doc["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    assert!(blocks.contains(&"172.20.0.0/16"));
    assert!(blocks.contains(&"100.64.0.0/10"));
    let mut sorted_blocks = blocks.clone();
    sorted_blocks.sort_unstable();
    assert_eq!(blocks, sorted_blocks);
    // The argv binds the exact document; the self-check re-verifies it.
    assert_eq!(a.command().last().unwrap(), a.document());
    assert_eq!(a.self_check().last().unwrap(), a.document());
    assert!(a.self_check().contains(&"--self-check".to_owned()));
    // The compiler refuses unrepresentable entries even from raw callers.
    let broken = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "192.168.1.50/32".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![443, 443],
            label: None,
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(firewall::compile(&broken, 219).is_err());
    let broken = compose::NetworkPolicy {
        allowed_endpoints: vec![compose::AllowedEndpoint {
            address: "not-an-address".into(),
            protocol: compose::Protocol::Tcp,
            ports: vec![443],
            label: None,
        }],
        ..compose::NetworkPolicy::default()
    };
    assert!(firewall::compile(&broken, 219).is_err());
}

#[test]
fn legacy_ip_only_settings_migrate_to_pending_without_activation() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    let cache = directory.path().join("cache");
    std::fs::create_dir_all(&data).unwrap();
    // A pre-endpoint settings file: IP-only exceptions with no ports.
    std::fs::write(
        data.join("settings.json"),
        r#"{
  "owner": "test-owner",
  "active": null,
  "previous": null,
  "ready": null,
  "highest_sequence": 2,
  "failed_sequence": null,
  "update_hours": 6,
  "cache_budget": 12884901888,
  "background": false,
  "subnet": null,
  "network_policy": {
    "additional_blocks": ["172.20.0.0/16"],
    "allowed_hosts": [
      { "address": "8.8.8.8" },
      { "address": "192.168.1.50", "label": "printer" },
      { "address": "100.68.97.86/32", "label": "model host" }
    ],
    "cgnat_hosts": []
  }
}"#,
    )
    .unwrap();
    let store = Store::open(data.clone(), cache.clone()).unwrap();
    let settings = store.settings().unwrap();
    // Nothing activates automatically: endpoints stay empty, user blocks stay.
    assert_eq!(
        settings.network_policy.additional_blocks,
        vec!["172.20.0.0/16".to_owned()]
    );
    assert!(settings.network_policy.allowed_endpoints.is_empty());
    assert!(settings.network_policy.cgnat_endpoints.is_empty());
    // The legacy entries stay listed disabled: public is unnecessary, private
    // and CGNAT await an explicit protocol/ports decision.
    assert!(settings.migrated_from_ip_only);
    assert_eq!(settings.pending_exceptions.len(), 3);
    assert_eq!(settings.pending_exceptions[0].address, "8.8.8.8");
    assert!(settings.pending_exceptions[0].unnecessary);
    assert_eq!(settings.pending_exceptions[1].address, "192.168.1.50");
    assert!(!settings.pending_exceptions[1].unnecessary);
    assert_eq!(
        settings.pending_exceptions[1].label.as_deref(),
        Some("printer")
    );
    assert_eq!(settings.pending_exceptions[2].address, "100.68.97.86/32");
    assert!(!settings.pending_exceptions[2].unnecessary);
    // The applied network is never trusted from migration alone.
    assert_eq!(settings.applied_network, None);
    // The original file is preserved verbatim for recovery.
    let backup: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("settings.pre-migration.json")).unwrap())
            .unwrap();
    assert_eq!(
        backup["network_policy"]["allowed_hosts"][1]["address"],
        serde_json::json!("192.168.1.50")
    );
    drop(store);
    // A subsequent save keeps the pending entries and the endpoint fields.
    let store = Store::open(data.clone(), cache).unwrap();
    let settings = store.settings().unwrap();
    assert!(settings.migrated_from_ip_only);
    assert_eq!(settings.pending_exceptions.len(), 3);
    store.save(&settings).unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("settings.json")).unwrap())
            .expect("settings stay JSON");
    assert_eq!(
        raw["pending_exceptions"][2]["address"],
        serde_json::json!("100.68.97.86/32")
    );
    assert_eq!(raw["migrated_from_ip_only"], serde_json::json!(true));
}
