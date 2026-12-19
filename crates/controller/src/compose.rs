use crate::{
    error::{Error, Result},
    manifest::Release,
};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeSet;

pub const OWNER_LABEL: &str = "io.deepseek.desktop.owner";
pub const BLOCKED: &[&str] = &[
    "192.168.1.0/24,blackhole",
    "192.168.127.0/24,blackhole",
    "169.254.0.0/16,blackhole",
    "10.0.0.0/8,blackhole",
    "172.16.0.0/12,blackhole",
    "192.168.0.0/16,blackhole",
    "100.64.0.0/10,blackhole",
];
/// Hosts explicitly allowed to leave the egress restrictions (the source
/// compose documents this "<ip>/32,<stack gateway>" escape hatch). The
/// rendered routes use the selected desktop subnet gateway.
pub const LAN_EXCEPTION: &str = "192.0.2.119/32";
/// Tailscale node `host.example.invalid` (resolved 2026-12-18). Its CGNAT
/// address falls inside the blackholed 100.64.0.0/10 range.
pub const TAILNET_EXCEPTION: &str = "192.0.2.86/32";
/// Every single-host exception appended to the blocked ranges.
pub const EXCEPTIONS: &[&str] = &[LAN_EXCEPTION, TAILNET_EXCEPTION];
fn bad() -> Error {
    Error::invalid(
        "The compose configuration contains unsupported isolation settings. Rebuild a compatible release.",
    )
}
fn map(value: &mut Value) -> Result<&mut Mapping> {
    value.as_mapping_mut().ok_or_else(bad)
}
fn value(text: &str) -> Value {
    Value::String(text.into())
}
fn list(texts: &[&str]) -> Value {
    Value::Sequence(texts.iter().map(|s| value(s)).collect())
}
fn set(mapping: &mut Mapping, key: &str, val: Value) {
    mapping.insert(value(key), val);
}

/// Narrowly specializes the source; unsupported additional privileges fail closed.
pub fn prepare(release: &Release, owner: &str, port: u16, subnet_octet: u8) -> Result<String> {
    if !crate::manifest::identifier(owner) || port == 0 {
        return Err(bad());
    }
    let mut doc: Value = serde_yaml_ng::from_str(&release.compose).map_err(|_| bad())?;
    let root = map(&mut doc)?;
    if root.keys().any(|k| {
        !matches!(
            k.as_str(),
            Some("services" | "networks" | "volumes" | "name" | "version")
        )
    }) {
        return Err(bad());
    }
    let services = map(root.get_mut("services").ok_or_else(bad)?)?;
    let actual: BTreeSet<_> = services.keys().filter_map(Value::as_str).collect();
    let expected: BTreeSet<_> = release.services.keys().map(String::as_str).collect();
    if actual != expected {
        return Err(bad());
    }
    for (service, config) in services {
        let service = service.as_str().ok_or_else(bad)?;
        let conf = map(config)?;
        for denied in [
            "privileged",
            "devices",
            "device_cgroup_rules",
            "cap_add",
            "network_mode",
            "pid",
            "ipc",
            "userns_mode",
            "extra_hosts",
            "env_file",
            "configs",
            "secrets",
            "extends",
            "develop",
            "post_start",
            "pre_stop",
        ] {
            if conf.contains_key(denied) {
                return Err(bad());
            }
        }
        if conf.get("read_only") != Some(&Value::Bool(true))
            || conf.get("cap_drop") != Some(&list(&["ALL"]))
            || conf.get("x-podman.no_hosts") != Some(&Value::Bool(true))
        {
            return Err(bad());
        }
        let security = conf
            .get("security_opt")
            .and_then(Value::as_sequence)
            .ok_or_else(bad)?;
        for required in [
            "no-new-privileges",
            "mask=/proc/kcore",
            "mask=/proc/sched_debug",
        ] {
            if !security.contains(&value(required)) {
                return Err(bad());
            }
        }
        if conf.get("networks") != Some(&list(&["default"])) {
            return Err(bad());
        }
        let mounts = conf
            .get("volumes")
            .and_then(Value::as_sequence)
            .ok_or_else(bad)?;
        if mounts.iter().any(|m| {
            m.as_str()
                .is_none_or(|s| s != "deepseek-harness-dev-data:/home/dshuser/data")
        }) {
            return Err(bad());
        }
        for required in ["mem_limit", "cpus", "pids_limit", "tmpfs", "healthcheck"] {
            if !conf.contains_key(required) {
                return Err(bad());
            }
        }
        conf.remove("build");
        conf.remove("profiles");
        conf.remove("container_name");
        conf.remove("environment");
        set(
            conf,
            "image",
            value(&release.tag(owner, &release.services[service])),
        );
        set(conf, "pull_policy", value("never"));
        // Omit restart: PyYAML used by podman-compose reads unquoted `no` as False.
        conf.remove("restart");
        if service == "harness" {
            set(conf, "ports", list(&[&format!("127.0.0.1:{port}:8080")]));
        } else if conf.contains_key("ports") {
            return Err(bad());
        }
        set(
            conf,
            "container_name",
            value(&format!("dsh-desktop-{owner}-{service}")),
        );
        let labels = conf
            .entry(value("labels"))
            .or_insert(Value::Mapping(Mapping::new()));
        set(map(labels)?, OWNER_LABEL, value(owner));
        let sysctls = conf
            .entry(value("sysctls"))
            .or_insert(Value::Mapping(Mapping::new()));
        let sysctls = map(sysctls)?;
        if sysctls.get("net.ipv4.ip_forward").and_then(Value::as_str) != Some("0") {
            return Err(bad());
        }
        set(sysctls, "net.ipv6.conf.all.disable_ipv6", value("1"));
    }
    let networks = map(root.get_mut("networks").ok_or_else(bad)?)?;
    if networks.len() != 1 {
        return Err(bad());
    }
    let network = map(networks.get_mut("default").ok_or_else(bad)?)?;
    if network.contains_key("external") || network.get("x-podman.routes") != Some(&list(BLOCKED)) {
        return Err(bad());
    }
    set(network, "name", value(&format!("dsh-desktop-{owner}-net")));
    set(network, "enable_ipv6", Value::Bool(false));
    set(
        network,
        "labels",
        serde_yaml_ng::to_value(std::collections::BTreeMap::from([(OWNER_LABEL, owner)]))
            .map_err(|_| bad())?,
    );
    let ipam: Value = serde_yaml_ng::from_str(&format!(
        "config:\n  - subnet: 10.89.{subnet_octet}.0/24\n    gateway: 10.89.{subnet_octet}.1\n"
    ))
    .map_err(|_| bad())?;
    set(network, "ipam", ipam);
    // Append the documented single-host exceptions through the stack gateway;
    // their more specific /32 prefixes override the blackhole routes inside the VM.
    let routes = network
        .get("x-podman.routes")
        .and_then(Value::as_sequence)
        .map(|sequence| {
            let mut routes: Vec<Value> = sequence.clone();
            routes.extend(
                EXCEPTIONS
                    .iter()
                    .map(|route| value(&format!("{route},10.89.{subnet_octet}.1"))),
            );
            Value::Sequence(routes)
        })
        .ok_or_else(bad)?;
    set(network, "x-podman.routes", routes);
    let volumes = map(root.get_mut("volumes").ok_or_else(bad)?)?;
    if volumes.len() != 1 {
        return Err(bad());
    }
    let volume = map(volumes
        .get_mut("deepseek-harness-dev-data")
        .ok_or_else(bad)?)?;
    if volume.contains_key("external") {
        return Err(bad());
    }
    set(volume, "name", value(&format!("dsh-desktop-{owner}-data")));
    set(
        volume,
        "labels",
        serde_yaml_ng::to_value(std::collections::BTreeMap::from([(OWNER_LABEL, owner)]))
            .map_err(|_| bad())?,
    );
    root.remove("name");
    serde_yaml_ng::to_string(&doc).map_err(|_| bad())
}
