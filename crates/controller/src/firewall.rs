//! Strongly typed firewall-policy compiler.
//!
//! User settings never reach a shell or a firewall command as text. The
//! controller compiles a validated [`NetworkPolicy`] into a canonical,
//! structured document that only the guard container consumes; the guard
//! translates that document into nftables rules deterministically. Display
//! labels never enter the document, so they can never enter the ruleset.
//!
//! Canonical form (the digest input): compact JSON with object keys sorted
//! alphabetically — exactly what `serde_json::to_string` on a
//! `serde_json::Value` produces (its default map serializes sorted) — matched
//! byte for byte by the guard's `json.dumps(policy, sort_keys=True,
//! separators=(",", ":"))`.
use crate::{
    compose::{NetworkPolicy, Protocol},
    error::{Error, Result},
    manifest::hash,
};
use serde_json::{Value, json};

/// Schema version of the guard policy document. The guard rejects anything
/// else, so a guard image can never silently misread a differently shaped
/// policy.
pub const GUARD_POLICY_VERSION: u32 = 1;
/// Port the shared-namespace product UI serves, published by the guard.
pub const PRODUCT_UI_PORT: u16 = 8080;
/// The guard is a policy installer and verifier, never a service: its limits
/// stay narrow and its verification code compares with lifecycle checks.
pub const GUARD_MEMORY_LIMIT: u64 = 128 * 1024 * 1024;
pub const GUARD_NANO_CPUS: u64 = 500_000_000;
pub const GUARD_PIDS_LIMIT: u64 = 64;

/// The compiled guard policy: the canonical document, its stable digest, and
/// the exact argv the compose renderer installs into the guard service.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GuardPolicy {
    document: String,
    digest: String,
    command: Vec<String>,
    self_check: Vec<String>,
}
impl GuardPolicy {
    /// The stable digest of the canonical policy document (SHA-256 hex).
    pub fn digest(&self) -> &str {
        &self.digest
    }
    /// Compose command argv for the guard container at startup.
    pub fn command(&self) -> &[String] {
        &self.command
    }
    /// Compose healthcheck argv: the guard's machine-readable self-check.
    /// It re-verifies the live ruleset against the policy and exits nonzero
    /// when the installed rules drift from the desired rules.
    pub fn self_check(&self) -> &[String] {
        &self.self_check
    }
    /// The canonical policy document itself, for controller-side verification.
    pub fn document(&self) -> &str {
        &self.document
    }
}

/// Compiles a validated policy into the canonical guard document.
/// `subnet_octet` selects the stack gateway whose DNS exception the guard
/// installs; blocked ranges are the protected baseline plus any additional
/// user blocks (canonical CIDRs without the Podman `,blackhole` marker).
pub fn compile(policy: &NetworkPolicy, subnet_octet: u8) -> Result<GuardPolicy> {
    let mut blocks: Vec<String> = Vec::new();
    for route in crate::compose::BLOCKED {
        let (cidr, _) = route
            .split_once(',')
            .ok_or_else(|| Error::invalid("The protected baseline is malformed."))?;
        blocks.push(cidr.to_owned());
    }
    for block in &policy.additional_blocks {
        if !blocks.iter().any(|existing| existing == block) {
            blocks.push(block.clone());
        }
    }
    blocks.sort();
    blocks.dedup();
    // The compiler never emits a rule it cannot express: every port is
    // re-validated and every address re-parsed here, even when callers pass
    // an already validated policy.
    let mut endpoints: Vec<Value> = Vec::new();
    for entry in policy
        .allowed_endpoints
        .iter()
        .chain(&policy.cgnat_endpoints)
    {
        if entry.ports.is_empty()
            || entry.ports.contains(&0)
            || entry.ports.windows(2).any(|w| w[0] == w[1])
        {
            return Err(Error::invalid(
                "The compiled firewall policy contains unrepresentable ports.",
            ));
        }
        let address = entry
            .address
            .trim_end_matches("/32")
            .parse::<std::net::Ipv4Addr>()
            .map_err(|_| {
                Error::invalid("The compiled firewall policy contains a malformed address.")
            })?;
        let protocol = match entry.protocol {
            Protocol::Tcp => "TCP",
            Protocol::Udp => "UDP",
        };
        endpoints.push(json!({
            "address": address.to_string(),
            "ports": entry.ports,
            "protocol": protocol,
        }));
    }
    // Canonical ordering by the canonical JSON of each endpoint entry.
    endpoints.sort_by(|a, b| {
        a.to_string()
            .cmp(&b.to_string())
            .then_with(|| a["address"].as_str().cmp(&b["address"].as_str()))
    });
    endpoints.dedup();
    let mut document = serde_json::Map::new();
    document.insert(
        "blocks".to_owned(),
        Value::Array(blocks.into_iter().map(Value::String).collect()),
    );
    document.insert("endpoints".into(), Value::Array(endpoints));
    document.insert("subnetOctet".into(), json!(u16::from(subnet_octet)));
    document.insert("uiPort".into(), json!(PRODUCT_UI_PORT));
    document.insert("version".into(), json!(GUARD_POLICY_VERSION));
    let document = serde_json::to_string(&Value::Object(document))
        .map_err(|_| Error::invalid("The firewall policy cannot be compiled."))?;
    let digest = hash(document.as_bytes());
    let argv = |extra: &[&str]| -> Vec<String> {
        let mut argv = vec!["python3".to_owned(), "/opt/dsh-guard/guard.py".to_owned()];
        argv.extend(extra.iter().map(|part| (*part).to_owned()));
        argv.push(document.clone());
        argv
    };
    Ok(GuardPolicy {
        digest,
        command: argv(&[]),
        self_check: argv(&["--self-check"]),
        document,
    })
}
