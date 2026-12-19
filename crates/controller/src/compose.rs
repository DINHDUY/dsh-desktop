use crate::{
    error::{Error, Result},
    manifest::Release,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeSet;

pub const OWNER_LABEL: &str = "io.deepseek.desktop.owner";
/// Protected egress baseline compiled into the application. It is never stored
/// in settings and cannot be removed through the settings UI, so a security
/// update can strengthen it without migrating anything. Entries are rendered
/// verbatim as "<cidr>,blackhole".
pub const BLOCKED: &[&str] = &[
    "192.168.1.0/24,blackhole",
    "192.168.127.0/24,blackhole",
    "169.254.0.0/16,blackhole",
    "10.0.0.0/8,blackhole",
    "172.16.0.0/12,blackhole",
    "192.168.0.0/16,blackhole",
    "100.64.0.0/10,blackhole",
];
/// Bounds for the user-configurable parts of the policy. Everything is bounded
/// so a settings file cannot inflate the rendered compose or the UI.
pub const ADDITIONAL_BLOCK_LIMIT: usize = 16;
pub const ALLOWED_HOST_LIMIT: usize = 32;
pub const LABEL_LIMIT: usize = 64;

fn invalid(what: &str) -> Error {
    Error::invalid(format!(
        "The network policy entry {what} is invalid. Network exceptions must be canonical IPv4 values inside blocked private or CGNAT space."
    ))
}
/// One explicitly allowed private destination. Hostnames are display labels
/// only; the address is a canonical IPv4 /32 host route.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedHost {
    pub address: String,
    #[serde(default)]
    pub label: Option<String>,
}
/// Desired egress exceptions owned by the desktop settings. The protected
/// baseline lives in BLOCKED and is never part of a settings file.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NetworkPolicy {
    pub additional_blocks: Vec<String>,
    pub allowed_hosts: Vec<AllowedHost>,
}
impl NetworkPolicy {
    /// The protected baseline for display: rendered baseline entries verbatim.
    pub fn protected_baseline() -> Vec<String> {
        BLOCKED.iter().map(|route| (*route).to_owned()).collect()
    }
}
/// Canonicalize and bound a user policy. All authoritative validation happens
/// here in Rust; the WebView only pre-checks for convenience. `subnet` is the
/// selected app subnet octet, when one has been chosen; entries that would
/// blackhole or except the app subnet itself are always rejected.
pub fn validate_policy(policy: &NetworkPolicy, subnet: Option<u8>) -> Result<NetworkPolicy> {
    if policy.additional_blocks.len() > ADDITIONAL_BLOCK_LIMIT
        || policy.allowed_hosts.len() > ALLOWED_HOST_LIMIT
    {
        return Err(invalid("list size"));
    }
    let mut blocks: Vec<String> = Vec::new();
    for block in &policy.additional_blocks {
        let (network, bits) =
            parse_cidr(block).ok_or_else(|| invalid(&format!("blocked range {block:?}")))?;
        let canonical = format!("{}/{}", std::net::Ipv4Addr::from(network), bits);
        if let Some(octet) = subnet
            && overlaps_app_subnet(network, bits, octet)
        {
            return Err(invalid("a range covering the desktop subnet"));
        }
        if !blocks.contains(&canonical) {
            blocks.push(canonical);
        }
    }
    let mut hosts: Vec<AllowedHost> = Vec::new();
    for host in &policy.allowed_hosts {
        let address = host.address.trim();
        let address = if address.contains('/') {
            // Only /32 host routes are supported.
            let (ip, prefix) = address
                .split_once('/')
                .ok_or_else(|| invalid(&format!("allowed host {:?}", host.address)))?;
            if prefix != "32" {
                return Err(invalid("an allowed host prefix other than /32"));
            }
            ip
        } else {
            address
        };
        let parsed: std::net::Ipv4Addr = address
            .parse()
            .map_err(|_| invalid(&format!("allowed host {:?}", host.address)))?;
        // Reject classes that are never legitimate private exceptions.
        if parsed.is_loopback()
            || parsed.is_unspecified()
            || parsed.is_multicast()
            || parsed.is_broadcast()
            || parsed.is_link_local()
            || parsed.octets()[0] == 100 && parsed.octets()[1] >= 64 && parsed.octets()[1] <= 127
            || parsed.octets()[0] == 10
                && parsed.octets()[1] == 89
                && subnet.is_some_and(|octet| parsed.octets()[2] == octet)
        {
            return Err(invalid(&format!("allowed host {address}")));
        }
        if subnet.is_none() && parsed.octets()[0] == 10 && parsed.octets()[1] == 89 {
            return Err(invalid(&format!("allowed host {address}")));
        }
        let canonical = format!("{parsed}/32");
        if hosts.iter().any(|h| h.address == canonical) {
            continue;
        }
        let label = match host.label.as_deref().map(str::trim) {
            Some("") | None => None,
            Some(label) => {
                if label.chars().count() > LABEL_LIMIT || label.chars().any(|c| c.is_control()) {
                    return Err(invalid("an allowed host label"));
                }
                Some(label.to_owned())
            }
        };
        hosts.push(AllowedHost {
            address: canonical,
            label,
        });
    }
    Ok(NetworkPolicy {
        additional_blocks: blocks,
        allowed_hosts: hosts,
    })
}
/// Canonicalize an IPv4 CIDR to (network address, prefix). Non-canonical
/// entries with host bits set, unknown prefixes or bad addresses are rejected.
fn parse_cidr(text: &str) -> Option<(u32, u32)> {
    let (ip, prefix) = text.split_once('/')?;
    let address: std::net::Ipv4Addr = ip.parse().ok()?;
    let bits: u32 = prefix.parse().ok()?;
    if bits > 32 {
        return None;
    }
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    let host = u32::from(address);
    if host & !mask != 0 {
        return None;
    }
    Some((host & mask, bits))
}
fn overlaps_app_subnet(network: u32, bits: u32, octet: u8) -> bool {
    let candidate = (10u32 << 24) | (89u32 << 16) | (u32::from(octet) << 8);
    if bits == 0 {
        return true;
    }
    let mask = u32::MAX << (32 - bits);
    (network & mask) == (candidate & mask)
}
/// The canonical expected Podman route set: the protected baseline blackholes,
/// any additional user blackholes, and one gateway-routed /32 exception per
/// allowed host. Compose rendering, stale-network reconciliation and
/// post-start isolation verification all consume this single source.
pub fn expected_routes(policy: &NetworkPolicy, subnet_octet: u8) -> Vec<String> {
    let mut routes: Vec<String> = BLOCKED.iter().map(|route| (*route).to_owned()).collect();
    for block in &policy.additional_blocks {
        routes.push(format!("{block},blackhole"));
    }
    for host in &policy.allowed_hosts {
        routes.push(format!("{},10.89.{subnet_octet}.1", host.address));
    }
    routes
}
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
/// `policy` may only add explicit user exceptions to the protected baseline;
/// it can never remove or weaken a baseline restriction.
pub fn prepare(
    release: &Release,
    owner: &str,
    port: u16,
    subnet_octet: u8,
    policy: &NetworkPolicy,
) -> Result<String> {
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
    // One source of truth for the expected routes: baseline blackholes, user
    // blackholes, then the documented "<ip>/32,<stack gateway>" exceptions
    // whose more specific /32 prefixes override the blackhole routes in the VM.
    set(
        network,
        "x-podman.routes",
        Value::Sequence(
            expected_routes(policy, subnet_octet)
                .iter()
                .map(|route| value(route))
                .collect(),
        ),
    );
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
