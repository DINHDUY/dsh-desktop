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
pub const ENDPOINT_LIMIT: usize = 32;
/// The CGNAT space is shared with ISP and overlay infrastructure, so only a
/// handful of explicitly confirmed addresses may be excepted from the
/// protected 100.64.0.0/10 blackhole.
pub const CGNAT_ENDPOINT_LIMIT: usize = 4;
/// Exact ports per endpoint entry; no all-ports option exists by design.
pub const PORTS_PER_ENDPOINT_LIMIT: usize = 8;
pub const LABEL_LIMIT: usize = 64;

fn invalid(what: &str) -> Error {
    Error::invalid(format!(
        "The network policy entry {what} is invalid. Exceptions are exact IPv4 services: a canonical address, TCP or UDP and explicit ports in 1..=65535. Loopback, unspecified, multicast, broadcast and link-local addresses can never be excepted, public addresses need no exception, ordinary private exceptions must sit inside RFC1918 space, and shared carrier-NAT (100.64.0.0/10) addresses are only exceptable through the small shared-address list."
    ))
}

/// One legacy (pre endpoint-exception) IP-only entry carried in a settings
/// file. It is preserved for recovery but never activates: old all-access
/// exceptions cannot be converted into port-scoped rules without the user
/// choosing protocol and ports explicitly.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyHost {
    pub address: String,
    #[serde(default)]
    pub label: Option<String>,
}

/// Legacy IP-only policy shape accepted during migration. New writes always
/// use the endpoint fields; readers of an old settings file see these instead.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoredLegacyPolicy {
    #[serde(default)]
    pub additional_blocks: Vec<String>,
    #[serde(default)]
    pub allowed_hosts: Vec<LegacyHost>,
    #[serde(default)]
    pub cgnat_hosts: Vec<LegacyHost>,
}

/// One legacy entry kept disabled pending an explicit user decision about
/// protocol and ports. The pending list is never applied to the network.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingException {
    pub address: String,
    #[serde(default)]
    pub label: Option<String>,
    /// True when the legacy entry is a public address: public egress is
    /// already available, so the entry is unnecessary rather than pending.
    pub unnecessary: bool,
}

/// Migration state derived from a raw settings file. `Store::settings`
/// consults it before parsing the current schema.
#[derive(Default)]
pub struct Migration {
    /// Legacy entries preserved as disabled pending entries, in file order.
    pub pending: Option<Vec<PendingException>>,
    /// Whether the file carried the legacy IP-only policy shape.
    pub legacy: bool,
}

impl NetworkPolicy {
    /// Deserializes a stored policy that may predate endpoint exceptions.
    /// Unknown fields always fail closed; legacy IP-only lists are reported
    /// for migration instead of being silently applied as all-port access.
    pub fn deserialize_stored(
        raw: &serde_json::Value,
        migration: &mut Migration,
    ) -> Result<NetworkPolicy> {
        let raw = raw
            .as_object()
            .ok_or_else(|| Error::invalid("The stored network policy is malformed."))?;
        if raw.contains_key("allowed_endpoints") || raw.contains_key("cgnat_endpoints") {
            // Current shape: strict parse, unknown fields rejected.
            return serde_json::from_value(serde_json::Value::Object(raw.clone()))
                .map_err(|_| Error::invalid("The stored network policy is malformed."));
        }
        migration.legacy = true;
        let legacy: StoredLegacyPolicy =
            serde_json::from_value(serde_json::Value::Object(raw.clone()))
                .map_err(|_| Error::invalid("The stored network policy is malformed."))?;
        // Preserve legacy entries for recovery; they never activate. Public
        // addresses are flagged unnecessary because public egress is open.
        let mut pending: Vec<PendingException> = Vec::new();
        for list in [&legacy.allowed_hosts, &legacy.cgnat_hosts] {
            for entry in list {
                let address = entry.address.trim().trim_end_matches("/32");
                let unnecessary = address
                    .parse::<std::net::Ipv4Addr>()
                    .map(|parsed| {
                        let cgnat_space =
                            parsed.octets()[0] == 100 && (64..=127).contains(&parsed.octets()[1]);
                        !cgnat_space && !in_rfc1918(parsed)
                    })
                    .unwrap_or(true);
                pending.push(PendingException {
                    address: entry.address.trim().to_owned(),
                    label: entry.label.clone(),
                    unnecessary,
                });
            }
        }
        migration.pending = Some(pending);
        Ok(NetworkPolicy {
            // Baseline protection stays active; only the user's exceptions
            // are withheld until they choose protocol and ports.
            additional_blocks: legacy.additional_blocks,
            allowed_endpoints: Vec::new(),
            cgnat_endpoints: Vec::new(),
        })
    }
}
/// Transport protocol of an endpoint exception. Rust is authoritative; the
/// interface mirrors the uppercase wire form for display.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Protocol {
    Tcp,
    Udp,
}
/// One explicitly allowed endpoint service: a canonical IPv4 /32 address, one
/// protocol and explicit exact ports. Hostnames are display labels only and
/// never enter the generated firewall ruleset.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedEndpoint {
    pub address: String,
    pub protocol: Protocol,
    pub ports: Vec<u16>,
    #[serde(default)]
    pub label: Option<String>,
}
/// Desired egress exceptions owned by the desktop settings. The protected
/// baseline lives in BLOCKED and is never part of a settings file.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NetworkPolicy {
    pub additional_blocks: Vec<String>,
    pub allowed_endpoints: Vec<AllowedEndpoint>,
    /// Narrow exceptions inside the protected CGNAT blackhole (100.64.0.0/10,
    /// e.g. one Tailscale peer). Each distinct address is additionally
    /// rendered as its own /32 route through the stack gateway, whose more
    /// specific prefix wins over the /10 blackhole; the firewall limits that
    /// route to the selected service, and the baseline itself is never
    /// removed.
    #[serde(default)]
    pub cgnat_endpoints: Vec<AllowedEndpoint>,
}
impl NetworkPolicy {
    /// The protected baseline for display: rendered baseline entries verbatim.
    pub fn protected_baseline() -> Vec<String> {
        BLOCKED
            .iter()
            .map(|route| route.split_once(',').expect("route").0.to_owned())
            .collect()
    }
}
/// Canonicalize and bound a user policy. All authoritative validation happens
/// here in Rust; the WebView only pre-checks for convenience. `subnet` is the
/// selected app subnet octet, when one has been chosen; entries that would
/// blackhole or except the app subnet itself are always rejected.
pub fn validate_policy(policy: &NetworkPolicy, subnet: Option<u8>) -> Result<NetworkPolicy> {
    if policy.additional_blocks.len() > ADDITIONAL_BLOCK_LIMIT
        || policy.allowed_endpoints.len() > ENDPOINT_LIMIT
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
    // One endpoint parser shared by both exception channels; `allow_cgnat`
    // selects which address classes are legitimate for this list. Ordinary
    // endpoints must sit inside protected RFC1918 space: public addresses
    // already have egress and can never be stored as private exceptions.
    fn endpoint(
        entry: &AllowedEndpoint,
        allow_cgnat: bool,
        subnet: Option<u8>,
        what: &str,
    ) -> Result<Option<AllowedEndpoint>> {
        if entry.ports.is_empty() || entry.ports.len() > PORTS_PER_ENDPOINT_LIMIT {
            return Err(invalid(&format!("{what} port list size")));
        }
        if entry.ports.contains(&0) {
            return Err(invalid(&format!("a {what} port of 0")));
        }
        let address = entry.address.trim();
        let address = if address.contains('/') {
            // Only /32 host routes are supported.
            let (ip, prefix) = address
                .split_once('/')
                .ok_or_else(|| invalid(&format!("{what} {:?}", entry.address)))?;
            if prefix != "32" {
                return Err(invalid(&format!("a {what} prefix other than /32")));
            }
            ip
        } else {
            address
        };
        let parsed: std::net::Ipv4Addr = address
            .parse()
            .map_err(|_| invalid(&format!("{what} {:?}", entry.address)))?;
        // Reject classes that are never legitimate exceptions; CGNAT space is
        // only accepted through the dedicated, bounded shared-address channel.
        if parsed.is_loopback()
            || parsed.is_unspecified()
            || parsed.is_multicast()
            || parsed.is_broadcast()
            || parsed.is_link_local()
            || is_cgnat(parsed) != allow_cgnat
            || (!allow_cgnat && !in_rfc1918(parsed))
            || parsed.octets()[0] == 10
                && parsed.octets()[1] == 89
                && subnet.is_some_and(|octet| parsed.octets()[2] == octet)
        {
            return Err(invalid(&format!("{what} {address}")));
        }
        if subnet.is_none() && parsed.octets()[0] == 10 && parsed.octets()[1] == 89 {
            return Err(invalid(&format!("{what} {address}")));
        }
        let canonical = format!("{parsed}/32");
        let label = match entry.label.as_deref().map(str::trim) {
            Some("") | None => None,
            Some(label) => {
                if label.chars().count() > LABEL_LIMIT || label.chars().any(|c| c.is_control()) {
                    return Err(invalid(&format!("a {what} label")));
                }
                Some(label.to_owned())
            }
        };
        // Exact ports only: canonicalize by sorting and removing duplicates.
        let mut ports = entry.ports.clone();
        ports.sort_unstable();
        ports.dedup();
        Ok(Some(AllowedEndpoint {
            address: canonical,
            protocol: entry.protocol,
            ports,
            label,
        }))
    }
    // Validation, then canonicalize and deduplicate address/protocol/port
    // tuples; one entry per distinct tuple wins, later duplicates drop.
    fn endpoints(
        list: &[AllowedEndpoint],
        cgnat: bool,
        subnet: Option<u8>,
        what: &str,
    ) -> Result<Vec<AllowedEndpoint>> {
        let limit = if cgnat {
            CGNAT_ENDPOINT_LIMIT
        } else {
            ENDPOINT_LIMIT
        };
        if list.len() > limit {
            return Err(invalid("the exception list size"));
        }
        let mut out: Vec<AllowedEndpoint> = Vec::new();
        for entry in list {
            if let Some(endpoint) = endpoint(entry, cgnat, subnet, what)?
                && !out.iter().any(|e| {
                    e.address == endpoint.address
                        && e.protocol == endpoint.protocol
                        && e.ports == endpoint.ports
                })
            {
                out.push(endpoint);
            }
        }
        Ok(out)
    }
    let allowed_endpoints =
        endpoints(&policy.allowed_endpoints, false, subnet, "allowed endpoint")?;
    let cgnat_endpoints = endpoints(
        &policy.cgnat_endpoints,
        true,
        subnet,
        "shared address endpoint",
    )?;
    Ok(NetworkPolicy {
        additional_blocks: blocks,
        allowed_endpoints,
        cgnat_endpoints,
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
/// True inside the shared carrier-NAT space (RFC 6598, 100.64.0.0/10).
fn is_cgnat(parsed: std::net::Ipv4Addr) -> bool {
    parsed.octets()[0] == 100 && (64..=127).contains(&parsed.octets()[1])
}
/// True inside protected RFC1918 private space.
fn in_rfc1918(parsed: std::net::Ipv4Addr) -> bool {
    match parsed.octets() {
        [10, ..] => true,
        [172, second, ..] if (16..=31).contains(&second) => true,
        [192, 168, ..] => true,
        _ => false,
    }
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
/// any additional user blackholes, and exactly one gateway-routed /32 override
/// per distinct allowed address (shared across both channels, since an
/// address is either ordinary-private or CGNAT, never both). The /32 only
/// overrides the parent blocked-range blackhole; the namespace firewall
/// limits the route to the selected endpoint services. Compose rendering,
/// stale-network reconciliation and post-start isolation verification all
/// consume this single source.
pub fn expected_routes(policy: &NetworkPolicy, subnet_octet: u8) -> Vec<String> {
    let mut routes: Vec<String> = BLOCKED.iter().map(|route| (*route).to_owned()).collect();
    for block in &policy.additional_blocks {
        routes.push(format!("{block},blackhole"));
    }
    let mut addresses: Vec<&str> = Vec::new();
    for host in policy
        .allowed_endpoints
        .iter()
        .chain(&policy.cgnat_endpoints)
    {
        if !addresses.contains(&host.address.as_str()) {
            addresses.push(&host.address);
        }
    }
    for address in addresses {
        routes.push(format!("{address},10.89.{subnet_octet}.1"));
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

/// Canonicalizes a user-selected host folder for the container `/data`
/// mount. Symlinks are resolved; missing folders, drive roots, control
/// characters and anything inside the application's own data or cache
/// directories are rejected so a misconfigured mount cannot shadow app state.
pub fn validate_data_mount(
    path: &str,
    protected: &[std::path::PathBuf],
) -> Result<std::path::PathBuf> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) || trimmed.len() > 4096 {
        return Err(invalid("a data folder path"));
    }
    let candidate = std::path::Path::new(trimmed);
    if !candidate.is_absolute() {
        return Err(invalid("a data folder path that is not absolute"));
    }
    let canonical = std::fs::canonicalize(candidate)
        .map_err(|_| invalid("a data folder path that does not exist"))?;
    if !canonical.is_dir() {
        return Err(invalid("a data folder path that is not a directory"));
    }
    if canonical.parent().is_none() {
        // The filesystem or drive root itself would expose the whole disk.
        return Err(invalid("a data folder path at the filesystem root"));
    }
    for guard in protected {
        // Guards must be canonicalized too: symlinked parents (for example
        // /var on macOS) would otherwise let the comparison pass incorrectly.
        let canonical_guard = match std::fs::canonicalize(guard) {
            Ok(guard) => guard,
            // A guard that does not exist yet cannot be shadowed by an
            // existing folder; fall back to the literal path.
            Err(_) => guard.clone(),
        };
        if canonical.starts_with(&canonical_guard) {
            return Err(invalid("a data folder path inside application data"));
        }
    }
    Ok(canonical)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedMount {
    pub name: String,
    pub path: String,
}

pub const NAMED_MOUNT_LIMIT: usize = 32;

pub fn validate_named_mounts(mounts: &[NamedMount]) -> Result<()> {
    let mut names = BTreeSet::new();
    if mounts.len() > NAMED_MOUNT_LIMIT {
        return Err(invalid("too many host folders"));
    }
    for mount in mounts {
        let name = mount.name.as_bytes();
        if name.is_empty()
            || name.len() > 64
            || !name[0].is_ascii_alphanumeric()
            || !name
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
            || !names.insert(&mount.name)
            || mount.path.is_empty()
            || mount.path.len() > 4096
            || mount.path.chars().any(char::is_control)
        {
            return Err(invalid("a host folder mapping"));
        }
    }
    Ok(())
}

/// Denial keys for every service regardless of role. Capabilities and
/// network attachment are decided per service below: the guard is the only
/// service that may carry `cap_add`, and the harness the only one that may
/// carry `network_mode`.
const DENIED_KEYS: &[&str] = &[
    "privileged",
    "devices",
    "device_cgroup_rules",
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
];
/// Keys the renderer owns outright. The harness may never carry them; only
/// the guard's publication and policy command are rendered below.
const DENIED_RENDERED_KEYS: &[&str] = &["ports", "command", "entrypoint"];

/// Narrowly specializes the source; unsupported additional privileges fail closed.
/// `policy` may only add explicit user exceptions to the protected baseline;
/// it can never remove or weaken a baseline restriction. `data_mount` adds one
/// user-owned bind mount at `/data`; named mounts are limited to `/mnt/<name>`.
/// The session volume is always kept.
/// The approved topology is exactly `guard` + `harness`: the guard owns the
/// single network attachment, the loopback publication and the egress
/// firewall; the harness shares the guard's network namespace and starts
/// only after the guard reports policy readiness.
pub fn prepare(
    release: &Release,
    owner: &str,
    port: u16,
    subnet_octet: u8,
    policy: &NetworkPolicy,
    data_mount: Option<&str>,
    named_mounts: &[NamedMount],
) -> Result<String> {
    if !crate::manifest::identifier(owner) || port == 0 {
        return Err(bad());
    }
    validate_named_mounts(named_mounts)?;
    let firewall = crate::firewall::compile(policy, subnet_octet)?;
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
    // Recognize only the exact approved guard/harness topology.
    if !actual.contains("guard") || !actual.contains("harness") || actual.len() != 2 {
        return Err(bad());
    }
    for (service, _) in services.clone() {
        let service = service.as_str().ok_or_else(bad)?.to_owned();
        let guard = service == "guard";
        let config = services
            .get_mut(serde_yaml_ng::Value::String(service.clone()))
            .expect("service");
        let conf = map(config)?;
        for denied in DENIED_KEYS {
            if conf.contains_key(denied) {
                return Err(bad());
            }
        }
        if !guard {
            for denied in DENIED_RENDERED_KEYS {
                if conf.contains_key(denied) {
                    return Err(bad());
                }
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
        // Capabilities and attachment are role-specific and fail closed.
        match (guard, conf.get("cap_add"), conf.get("network_mode")) {
            // The guard keeps exactly CAP_NET_ADMIN and the default attachment.
            (true, Some(caps), None) => {
                if caps != &list(&["NET_ADMIN"]) {
                    return Err(bad());
                }
                if conf.get("networks") != Some(&list(&["default"])) {
                    return Err(bad());
                }
                if conf.contains_key("volumes") {
                    return Err(bad());
                }
            }
            // The harness shares the guard namespace and has no capabilities.
            (false, None, Some(mode)) => {
                if mode.as_str() != Some("service:guard") {
                    return Err(bad());
                }
                if conf.contains_key("networks") {
                    return Err(bad());
                }
            }
            _ => return Err(bad()),
        }
        if !guard {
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
            if data_mount.is_some() || !named_mounts.is_empty() {
                let mut volumes = mounts.to_vec();
                let mut add_mount = |source: &str, target: &str| {
                    let mut mount = Mapping::new();
                    set(&mut mount, "type", value("bind"));
                    set(&mut mount, "source", value(source));
                    set(&mut mount, "target", value(target));
                    set(&mut mount, "read_only", Value::Bool(false));
                    volumes.push(Value::Mapping(mount));
                };
                if let Some(text) = data_mount {
                    add_mount(text, "/data");
                }
                for mount in named_mounts {
                    add_mount(&mount.path, &format!("/mnt/{}", mount.name));
                }
                set(conf, "volumes", Value::Sequence(volumes));
            }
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
            value(&release.tag(owner, &release.services[&service])),
        );
        set(conf, "pull_policy", value("never"));
        // Omit restart: PyYAML used by podman-compose reads unquoted `no` as False.
        conf.remove("restart");
        if guard {
            // The namespace-owning guard publishes the loopback UI port and
            // runs only the policy document plus its own verifier.
            set(conf, "ports", list(&[&format!("127.0.0.1:{port}:8080")]));
            set(
                conf,
                "command",
                Value::Sequence(firewall.command().iter().map(|part| value(part)).collect()),
            );
            // The guard healthcheck is the machine-readable self-check:
            // it reports the digest of the installed rules and fails when
            // they drift, so compose never starts the harness on an
            // unfiltered window.
            let mut test = vec![value("CMD")];
            test.extend(firewall.self_check().iter().map(|part| value(part)));
            let mut healthcheck = Mapping::new();
            set(&mut healthcheck, "test", Value::Sequence(test));
            set(&mut healthcheck, "interval", value("5s"));
            set(&mut healthcheck, "timeout", value("3s"));
            set(&mut healthcheck, "start_period", value("2s"));
            set(
                &mut healthcheck,
                "retries",
                serde_yaml_ng::to_value(24u32).map_err(|_| bad())?,
            );
            set(conf, "healthcheck", Value::Mapping(healthcheck));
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
