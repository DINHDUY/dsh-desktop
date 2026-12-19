# Security remediation plan

This plan addresses findings SR-01, SR-02 and SR-06 from the [December 18, 2026 security review](SECURITY-REVIEW-2026-12-18.md). Implement dependency remediation first, then replace the hard-coded LAN and tailnet routes with a secure, user-configurable network policy in the native setup/splash window. Do not publish an intermediate release: both increments must pass their completion gates before new artifacts are promoted.

This document describes intended behavior, not completed work. The current implementation and executed checks remain authoritative evidence.

## Confirmed requirements

- Remove both user-specific host exceptions from maintained source, tests, comments, and generated defaults.
- Default every new and existing installation to no allowed private hosts.
- Expose network isolation settings through the existing setup window opened by the **Sandbox settings** menu item.
- Show the mandatory blocked-network baseline, allow additional blocked CIDRs, and support explicit single-host exceptions.
- Preserve authenticated loopback UI access, rootless Podman, private-network blackholes, native-command separation, ownership checks, and fail-closed effective-state verification.
- Never restart an active session automatically after a settings edit. Apply network-policy changes only at the next start or explicit restart.
- Keep private network identifiers, credentials, startup tokens, and signing material out of diagnostics and persisted task memory.

## Security decisions

The setup UI must not be able to remove the mandatory private-network baseline. Making the baseline removable would turn a settings feature into an isolation bypass. The UI therefore presents two distinct block lists:

1. **Protected blocks:** app-defined private, link-local, Podman-forwarding, and CGNAT ranges. These are visible and read-only.
2. **Additional blocks:** user-defined IPv4 CIDRs that may be added or removed.

Allowed destinations are a separate, explicit allowlist. It defaults empty and supports only canonical IPv4 host routes (`/32`) inside otherwise blocked RFC1918 or CGNAT space. Hostnames are display labels only: the app must not resolve and persist a hostname because its address can change between validation and use.

Always reject exceptions for loopback, unspecified, multicast, link-local, broadcast, the Podman forwarding range, and the desktop's app-owned subnet. Bound every list and field length, canonicalize entries before saving, reject duplicates, and perform all authoritative validation in Rust rather than trusting the WebView.

## Increment 1 — Patch dependencies and add advisory gates

### Dependency changes

Update the exact direct pins and regenerate the lockfiles with the smallest compatible graph change:

| Dependency         | Reviewed version |                                     Target |
| ------------------ | ---------------: | -----------------------------------------: |
| `serde`            |  1.0.229, yanked |                                    1.0.230 |
| `serde_json`       |          1.0.154 |   1.0.157 or later compatible stable patch |
| `curve25519-dalek` |            5.0.0 |                                      5.1.0 |
| `cookie`           |           0.18.2 |                                     0.18.3 |
| `url`              |            2.5.8 |                                      2.5.9 |
| Vite               |            8.3.6 | 8.4.4 or later compatible stable 8.x patch |

`serde` and `serde_json` are workspace pins. The other Rust packages are transitive through Ed25519, Reqwest, Tauri, and the updater, so update their existing compatible lockfile resolutions rather than adding unused direct dependencies solely to force versions.

Review all remaining RustSec warnings after the six actionable vulnerabilities are gone. In particular, inspect the Linux `glib` path and the unmaintained packages reported through Tauri. Prefer a compatible stable Tauri 2.x update when it removes an advisory. If an upstream dependency has no fixed stable path, record a narrow, dated rationale and affected platforms; do not describe an allowlist as a fix.

### Repeatable audit entrypoint

Add one documented, noninteractive command used locally and in CI that runs:

- full `pnpm audit` against the frozen lockfile;
- `cargo audit` against `Cargo.lock` using a pinned cargo-audit version;
- a check rejecting yanked direct dependencies;
- any explicitly reviewed advisory exceptions from a version-controlled policy file.

Pin any audit action or installer by immutable version or commit following the existing workflow convention. The ordinary pull-request workflow must remain read-only and receive no release secrets.

### Increment 1 acceptance criteria

- Full npm audit reports no actionable advisory.
- RustSec reports none of the six vulnerabilities recorded in the review.
- Direct dependencies are not yanked.
- Remaining warnings have an owning dependency path, affected platform, rationale, and follow-up condition.
- Formatting, linting, type checking, deterministic tests, frontend build, and native build pass using the final lockfiles.
- Linux compilation specifically exercises the dependency path that includes GTK/GLib.
- No installer or channel is published from this intermediate state.

## Increment 2 — Configurable network isolation

### Native data model and migration

Add a serializable `NetworkPolicy` owned by the controller settings:

```text
NetworkPolicy
├── additional_blocks: list of canonical IPv4 CIDRs
└── allowed_hosts
    ├── address: canonical IPv4 /32
    └── label: optional bounded display text
```

The protected baseline is compiled into the application and is not stored in settings. This ensures a security update can strengthen mandatory blocks without migrating every settings file.

Add the desired policy and last successfully applied policy, or equivalent canonical policy hashes, to persisted settings. Deserialize missing fields with secure defaults so version 1.0.0 settings migrate to:

- no additional blocks;
- no allowed hosts;
- applied state unknown until the next verified launch.

Mark a policy applied only after compose startup and effective Podman route verification both succeed. A failed launch must retain the desired policy, preserve sessions, and report that the policy remains unapplied.

### Central route policy

Refactor route construction into one controller function that produces the canonical expected set from:

- protected baseline blocks;
- validated additional blocks;
- validated `/32` exceptions routed through the selected app subnet gateway.

Use that same expected set for compose rendering, stale-network reconciliation, and post-start isolation verification. This avoids separate rendering and inspection rules drifting apart.

Remove the existing LAN and tailnet constants and the static `EXCEPTIONS` list. With the default policy, rendered compose must contain exactly the protected blackholes and no gateway exception routes.

Continue requiring the packaged source compose to contain the protected source restrictions. Desktop specialization may strengthen them or add explicit user exceptions but must still reject unsupported source privileges, external networks, or missing baseline isolation.

### Lifecycle behavior

- Saving settings validates and persists the desired policy without changing a running network.
- If desired and applied policies differ while the sandbox is ready, status reports `restart_required`.
- Explicit restart stops owned containers, reconciles or recreates the now-idle owned network, applies the desired routes, and verifies the result before reopening the product WebView.
- If an owned network has mismatched routes while containers are attached, fail closed rather than removing or mutating an active network.
- Crash recovery re-evaluates actual Podman routes; persisted `applied` state alone is never evidence of isolation.
- Cleanup remains limited to app-owned resources and must not change unrelated Podman networks.

### Native command and permissions

Add a `set_network_policy` command that:

1. accepts structured data rather than compose fragments or command text;
2. repeats all validation natively;
3. persists settings atomically;
4. updates the status snapshot and restart-required flag;
5. is callable only by the bundled setup window.

Register its generated Tauri permission in the build manifest and setup capability. Add it to the native smoke-test denial list so authenticated container content proves it cannot read or change the network policy. The product WebView must retain no native capability.

### Setup/splash Settings UI

Add a **Network isolation** section below the existing lifecycle/update controls:

- a read-only list of protected blocked ranges, each marked **Protected**;
- an editable list of additional blocked CIDRs;
- an editable list of allowed private hosts with optional labels;
- inline validation errors from owned frontend checks, while treating native errors as authoritative;
- **Save network policy** and **Reset to secure defaults** actions;
- a visible **Restart required** notice and the existing explicit restart action.

Display this warning adjacent to the allowlist:

> Every process and agent command inside the sandbox can contact an allowed host. Do not allow routers, storage administration, credential services, or other sensitive endpoints.

Render every stored label and address through `textContent`, never HTML. Preserve keyboard navigation, narrow-window layout, light/dark appearance, and the strict setup CSP. Keep automatic initial startup: secure defaults need no pre-start decision, while later edits apply through an explicit restart.

### Affected implementation areas

- `Cargo.toml`, `Cargo.lock`, `package.json`, `pnpm-lock.yaml`
- `.github/workflows/checks.yml` and the documented local check entrypoint
- `crates/controller/src/{compose,lifecycle,storage}.rs`
- `crates/controller/examples/render.rs`
- `crates/controller/tests/{policy,podman}.rs`
- `src-tauri/{build.rs,capabilities/setup.json,permissions/autogenerated}`
- `src-tauri/src/{main,smoke}.rs`
- `src/{main,model,copy,style}.ts` and UI/model tests
- README, configuration, status, and security-review documentation

### Increment 2 behavior tests

Add deterministic coverage for:

- migration from a settings file without network-policy fields;
- an empty allowlist and protected blocks as the default;
- canonicalization, deduplication, count/length limits, and rejected IPv4 classes;
- rejection of hostnames and non-`/32` exceptions;
- additional blackhole routes and explicit gateway exceptions;
- exact route comparison, including missing, stale, wrong-gateway, and unexpected routes;
- compose rendering with no default exception;
- desired/applied state and restart-required transitions;
- failed reconciliation without damage to attached or unrelated networks;
- atomic settings persistence and recovery after interruption;
- frontend add/remove/reset/save behavior, native validation errors, safe label rendering, keyboard access, and narrow layouts;
- denial of `set_network_policy` from the real product WebView.

Extend the real Podman test to inspect the effective default routes, apply a test-owned exception, restart, verify the changed routes, remove it, restart again, and verify restoration of the secure default. Do not probe the formerly hard-coded real hosts.

## Final verification and release gate

After the latest change, run:

1. the new advisory audit entrypoint;
2. `pnpm check`;
3. `pnpm test:ui` with visual self-review of the Settings section;
4. the isolated real Podman integration test;
5. the actual Tauri native smoke test, including the new command denial;
6. signed installer builds and signature/notarization verification;
7. platform CI for macOS arm64/x64, Windows x64, and Linux arm64/x64;
8. clean-machine installation and restart-required network-policy acceptance on each supported platform.

Before release, search the maintained tree to confirm that the former LAN address, tailnet hostname/address, old exception constant names, and comments describing those exceptions are absent. This does not remove already published history; history rewriting or remote artifact removal requires separate authorization and still cannot retract third-party copies.

Update the [security review](SECURITY-REVIEW-2026-12-18.md) with remediation revisions and exact final evidence. Publish only after both increments pass, using a new signed version rather than replacing version 1.0.0 artifacts in place.

## Completion criteria

This remediation is complete only when:

- the recorded actionable dependency advisories are absent from final lockfiles and artifacts;
- the maintained source contains no user-specific network destination;
- secure defaults create no private-host exception route;
- settings cannot remove the protected baseline;
- only the setup WebView can change the desired policy;
- a policy change requires an explicit safe restart and effective routes are verified afterward;
- failure, cancellation, restart, and recovery preserve sessions and unrelated Podman resources;
- all required deterministic, real Podman, native WebView, installer, and platform checks pass on the final files;
- documentation describes the actual residual limitations without claiming that rootless containment prevents access to explicitly allowed hosts.
