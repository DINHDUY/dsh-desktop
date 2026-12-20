#!/usr/bin/env python3
"""Network-guard policy installer and verifier.

The guard shares its network namespace with the harness and owns the single
Podman network attachment. It consumes exactly one structured, controller-
validated policy document (compact JSON, argv); no user text is ever
interpolated into a shell or firewall command. Rules are generated as an
nftables batch file and applied with `nft -f` through argv only.

Modes:
  guard.py <policy-json>            apply, verify the snapshot, then idle
  guard.py --self-check <policy>    print {"digest":..,"verified":..} and exit

The self-check reports the digest of the rules actually installed: the
canonical policy digest plus a comparison of the live rule listing against
the snapshot captured at install time (volatile counters normalized away).
It exits nonzero when they differ, so a health status alone is never
sufficient evidence.
"""
import hashlib
import ipaddress
import json
import os
import re
import subprocess
import sys
import time

RUN = "/run/dsh-guard"
TABLE = "dsh_guard"
NFT = "/usr/sbin/nft"
PROTECTED_BASELINE = [
    "192.168.1.0/24",
    "192.168.127.0/24",
    "169.254.0.0/16",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "100.64.0.0/10",
]
# Volatile accounting rendered by `nft list`; normalized away before the
# installed-versus-live snapshot comparison.
COUNTER = re.compile(rb" counter packets \d+ bytes \d+")


class PolicyError(ValueError):
    pass


def canonical(policy: dict) -> str:
    return json.dumps(policy, sort_keys=True, separators=(",", ":"))


def ipv4(text: str) -> ipaddress.IPv4Network:
    # Strict: a single canonical IPv4 network, nothing else.
    try:
        network = ipaddress.ip_network(text, strict=True)
    except ValueError as error:
        raise PolicyError(f"malformed CIDR {text!r}") from error
    if network.version != 4:
        raise PolicyError(f"non-IPv4 CIDR {text!r}")
    return network


def ipv4_host(text: str) -> ipaddress.IPv4Address:
    try:
        address = ipaddress.IPv4Address(text)
    except ValueError as error:
        raise PolicyError(f"malformed address {text!r}") from error
    return address


def validate(policy) -> dict:
    if not isinstance(policy, dict):
        raise PolicyError("policy document is not an object")
    if set(policy) != {"version", "subnetOctet", "uiPort", "blocks", "endpoints"}:
        raise PolicyError("unexpected policy fields")
    if policy["version"] != 1 or not isinstance(policy["version"], int):
        raise PolicyError("unsupported policy version")
    octet = policy["subnetOctet"]
    if not isinstance(octet, int) or isinstance(octet, bool) or not 1 <= octet <= 254:
        raise PolicyError("invalid subnet octet")
    port = policy["uiPort"]
    if not isinstance(port, int) or isinstance(port, bool) or not 1 <= port <= 65535:
        raise PolicyError("invalid UI port")
    blocks = policy["blocks"]
    if not isinstance(blocks, list) or len(blocks) > 64:
        raise PolicyError("invalid blocks list")
    for block in blocks:
        if not isinstance(block, str):
            raise PolicyError("non-string block")
        ipv4(block)
    endpoints = policy["endpoints"]
    if not isinstance(endpoints, list) or len(endpoints) > 64:
        raise PolicyError("invalid endpoints list")
    seen = set()
    for endpoint in endpoints:
        if not isinstance(endpoint, dict) or set(endpoint) != {
            "address",
            "protocol",
            "ports",
        }:
            raise PolicyError("unexpected endpoint fields")
        ipv4_host(endpoint["address"])
        if endpoint["protocol"] not in ("TCP", "UDP"):
            raise PolicyError("invalid endpoint protocol")
        ports = endpoint["ports"]
        if not isinstance(ports, list) or not 1 <= len(ports) <= 8:
            raise PolicyError("invalid endpoint ports")
        for value in ports:
            if (
                not isinstance(value, int)
                or isinstance(value, bool)
                or not 1 <= value <= 65535
            ):
                raise PolicyError("invalid endpoint port")
        key = (endpoint["address"], endpoint["protocol"], tuple(ports))
        if key in seen:
            raise PolicyError("duplicate endpoint")
        seen.add(key)
    return policy


def rules(policy: dict) -> str:
    """Deterministically render the nftables batch for a validated policy."""
    gateway = f"10.89.{policy['subnetOctet']}.1"
    ui_port = policy["uiPort"]
    lines = [
        f"table inet {TABLE} {{",
        "  chain guard_output {",
        "    type filter hook output priority 0; policy drop;",
        # 1. response traffic
        "    ct state established,related accept",
        # 2. loopback within the shared namespace
        '    oifname "lo" accept',
        # 3. DNS to the network gateway only
        f"    ip daddr {gateway} udp dport 53 accept",
        f"    ip daddr {gateway} tcp dport 53 accept",
        # 4. drop every other packet addressed to the gateway
        f"    ip daddr {gateway} drop",
    ]
    # 5. explicit endpoint tuples before their parent blocked ranges
    for endpoint in policy["endpoints"]:
        transport = endpoint["protocol"].lower()
        ports = ", ".join(str(port) for port in endpoint["ports"])
        lines.append(
            f"    ip daddr {endpoint['address']} {transport} dport {{{ports}}} accept"
        )
    # 6./7. protected baseline, then user-added blocks, as separate rules
    baseline = [b for b in PROTECTED_BASELINE if b in policy["blocks"]]
    additional = [b for b in policy["blocks"] if b not in PROTECTED_BASELINE]
    for group in (baseline, additional):
        if group:
            members = ", ".join(group)
            lines.append(f"    ip daddr {{{members}}} drop")
    # 8. remaining public IPv4 egress (the ip selector never matches IPv6)
    lines.append("    ip daddr 0.0.0.0/0 accept")
    # 9. IPv6 is defense-in-depth dropped
    lines.append("    meta nfproto ipv6 drop")
    lines += [
        "  }",
        "  chain guard_input {",
        "    type filter hook input priority 0; policy drop;",
        "    ct state established,related accept",
        '    iifname "lo" accept',
        # the published UI port reaches the namespace on the container port
        f"    tcp dport {ui_port} accept",
        "    meta nfproto ipv6 drop",
        "  }",
        "}",
        "",
    ]
    return "\n".join(lines)


def listing() -> bytes:
    """Live listing of the guard table with volatile counters normalized."""
    result = subprocess.run(
        [NFT, "list", "table", "inet", TABLE],
        capture_output=True,
    )
    if result.returncode != 0:
        raise PolicyError("the guard firewall table is not installed")
    return COUNTER.sub(b"", result.stdout)


def apply(policy_json: str) -> None:
    policy = validate(json.loads(policy_json))
    os.makedirs(RUN, exist_ok=True)
    rules_path = os.path.join(RUN, "rules.nft")
    with open(rules_path, "w", encoding="utf-8") as handle:
        handle.write(rules(policy))
    subprocess.run([NFT, "-f", rules_path], capture_output=True, check=True)
    with open(os.path.join(RUN, "installed"), "wb") as handle:
        handle.write(listing())
    digest = hashlib.sha256(canonical(policy).encode()).hexdigest()
    with open(os.path.join(RUN, "digest"), "w", encoding="utf-8") as handle:
        handle.write(digest)


def self_check(policy_json: str) -> int:
    digest = ""
    verified = False
    try:
        policy = validate(json.loads(policy_json))
        digest = hashlib.sha256(canonical(policy).encode()).hexdigest()
        # Fail closed when the document digest differs from the digest recorded
        # for the rules actually installed at startup, or when the live rules
        # no longer match the installed snapshot.
        with open(os.path.join(RUN, "digest"), encoding="utf-8") as handle:
            installed_digest = handle.read().strip()
        with open(os.path.join(RUN, "installed"), "rb") as handle:
            installed = handle.read()
        verified = installed_digest == digest and listing() == installed
    except (OSError, ValueError, PolicyError, subprocess.SubprocessError):
        verified = False
    print(json.dumps({"digest": digest, "verified": verified}))
    return 0 if verified else 3


def main(argv: list[str]) -> int:
    if len(argv) == 3 and argv[1] == "--self-check":
        return self_check(argv[2])
    if len(argv) != 2:
        print("usage: guard.py [--self-check] <policy-json>", file=sys.stderr)
        return 2
    try:
        apply(argv[1])
    except (OSError, ValueError, PolicyError, subprocess.SubprocessError) as error:
        print(f"guard policy installation failed: {error}", file=sys.stderr)
        return 1
    # The container must stay alive while it owns the namespace and rules.
    while True:
        time.sleep(3600)


if __name__ == "__main__":
    sys.exit(main(sys.argv))