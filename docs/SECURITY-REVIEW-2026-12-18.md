# Security review — December 18, 2026

## Executive summary

The source repository is moderately safe to expose, but the application is not security-ready for public distribution in its reviewed state.

- **Public-source safety:** 6/10. No real credential was found in reachable Git history, ignored secret paths are configured correctly, and public CI uses narrow permissions. Tracked files nevertheless disclose host-specific operational details.
- **Published-installer safety:** 3/10. The signed macOS application contains a native dependency graph with six known RustSec vulnerabilities. The development toolchain also includes a critical Vite advisory.
- **Confirmed public credential leak:** none found.
- **Release recommendation:** pause further promotion of version 1.0.0, remediate the high-severity findings, rotate locally exposed credentials and signing keys, then rebuild, re-sign, and re-release.

The repository was already public during the review. Local `HEAD` was `bcd75d4` on `master`, one commit ahead of public `origin/main` at `16be4c5`. The worktree was clean. The local-only commit changes the README and does not add a credential, but some of its isolation claims are broader than the implemented network policy.

## Scope and method

The review covered:

- reachable Git history, ignored files, local Git object storage, remotes, and published GitHub release metadata;
- JavaScript and Rust dependency advisories and lockfiles;
- Tauri capabilities, CSP, WebView navigation, native command authorization, updater configuration, and release signing;
- Podman command execution, container ownership, compose transformation, effective isolation checks, authentication, archives, persistence, rollback, and updates;
- GitHub Actions triggers, permissions, action pinning, secret use, and self-hosted runner exposure;
- the built macOS application bundle and its bundled OCI image, using filename and credential-format scans without recording matched secret values.

This was a source and artifact self-review, not an independent penetration test. A custom credential-pattern scan was used because dedicated secret-scanner binaries were not installed. The real Podman integration test and the Windows/Linux native matrix were not rerun.

## Findings

### SR-01 — High: known vulnerabilities in the shipped native dependency graph

`cargo audit` reported six vulnerabilities in 530 locked Rust dependencies:

| Package            | Reviewed version | Advisory                                                | Minimum patched version |
| ------------------ | ---------------: | ------------------------------------------------------- | ----------------------: |
| `cookie`           |           0.18.2 | RUSTSEC-2026-0594                                       |                  0.18.3 |
| `curve25519-dalek` |            5.0.0 | RUSTSEC-2026-0620                                       |                   5.1.0 |
| `serde_json`       |          1.0.154 | RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0659 |                 1.0.157 |
| `url`              |            2.5.8 | RUSTSEC-2026-0592                                       |                   2.5.9 |

The direct `serde_json` pin is in [Cargo.toml](../Cargo.toml), while `ed25519-dalek`, `reqwest`, and the cookie-enabled HTTP client are declared in [the controller manifest](../crates/controller/Cargo.toml). This matters because the application parses untrusted update and runtime JSON, and `curve25519-dalek` is beneath the Ed25519 validation used for the container update channel.

RustSec also reported an unsound Linux `glib` dependency, several unmaintained transitive packages, and yanked `serde` and `pin-project-lite` releases. These warnings require dependency-path review even where the vulnerable API is not known to be exercised.

**Recommendation:** update the direct pins and their upstream Tauri/Reqwest dependency paths, regenerate `Cargo.lock`, rerun `cargo audit`, run the complete deterministic and native tests, and publish newly signed artifacts. Do not treat compilation alone as evidence that the advisories are remediated.

### SR-02 — High: the sandbox deliberately routes to user-specific private hosts

[The compose policy](../crates/controller/src/compose.rs) hard-codes two single-host exceptions: one LAN destination and one named tailnet destination. It injects routes through the Podman stack gateway and later requires those routes during effective-isolation verification.

This has two effects:

1. Compromised or agent-controlled container code can attempt lateral access to those destinations despite the stated private-network blackholes.
2. The public source discloses user-specific network identifiers.

The exceptions are not required by the general desktop architecture and conflict with broad claims that mistakes stay entirely inside the container. Rootless Podman limits host privilege, but it does not make explicitly routed network services unreachable.

**Recommendation:** remove the exceptions from the product default and its tests. If an exception is a real product requirement, make it an explicit, narrowly validated user setting that defaults off, clearly describes the risk, and is covered by platform-specific network tests. Treat the already published identifiers as disclosed and rotate or rename them if they are sensitive.

### SR-03 — High locally: private signing keys were copied into readable Git objects

The updater private key, container-channel private key, and updater public-key file were absent from every reachable commit. However, their exact blobs existed as unreachable loose objects in this local `.git/objects` database. The loose objects were mode `0444` beneath directories mode `0755`. The ignored `.credentials` file was also mode `0644` and contained a configured Apple app password.

Normal Git pushes do not transfer unreachable objects, so this is not evidence that the keys reached GitHub. It does mean the intended `0600` permissions on the original key files no longer protect their copies from other local users. Because these keys authorize software and container updates, the impact of local disclosure is high.

**Recommendation:** rotate the updater and container signing keys and the Apple app-specific password; make `.credentials` mode `0600`; keep the replacement private keys outside the repository directory; and replace or securely clean the local clone. With no recorded downloads of the application updater artifacts at review time, reissuing the initial release under a new updater trust root is simpler than preserving an old key. If any client installed version 1.0.0, plan updater-key rotation carefully because that client embeds the old public key.

### SR-04 — Medium: tracked operational and personal metadata is unsuitable for a minimal public repository

[Project memory](../.agents/memory.md), [implementation status](STATUS.md), source comments, and Git commit metadata disclose a personal email address, local paths and username, machine/workload identifiers, provider troubleshooting context, network identifiers, signing-team metadata, and notarization submission identifiers. Most of these are not authentication secrets, but together they increase privacy and reconnaissance exposure.

The information is already in public history. Deleting it from the current tree cannot retract copies held by GitHub caches, forks, or third parties.

**Recommendation:** reduce tracked memory/status material to portable engineering facts, use a GitHub no-reply commit address if desired, and remove host-specific identifiers from future commits. Rewrite history only if the privacy benefit justifies disruption, and still treat disclosed identifiers as disclosed.

### SR-05 — Medium: public-repository security governance is incomplete

The repository had no `SECURITY.md`, Dependabot configuration, dependency-review workflow, automated `cargo audit` or `pnpm audit` gate, or `CODEOWNERS` file. The existing checks therefore passed while advisories remained in the locked dependency graph.

**Recommendation:** document private vulnerability reporting, enable supported GitHub security features, add lockfile advisory checks to CI, and protect the default branch and release environments. Audit jobs should fail on actionable advisories while maintaining an explicit, reviewed allowlist for warnings that cannot immediately be removed.

### SR-06 — Medium: critical Vite advisory in the development toolchain

Full `pnpm audit` reported GHSA-p4f5-76q4-ffq7 for Vite 8.3.6, described as remote code execution through a network-exposed development server. The production dependency audit passed, and [the development command](../package.json) binds Vite to `127.0.0.1`, which materially reduces remote reachability. It does not justify retaining a known critical version.

**Recommendation:** update Vite to at least 8.3.7, update the lockfile, rerun frontend tests and builds, and retain the explicit loopback bind.

## Positive controls observed

- The product WebView is limited to its selected authenticated loopback origin, denies new windows, and has no Tauri capability. Native lifecycle commands additionally check the setup window and bundled/development origin in [the Tauri entry point](../src-tauri/src/main.rs).
- The setup interface uses a restrictive CSP and a capability containing only the intended lifecycle/update commands in [Tauri configuration](../src-tauri/tauri.conf.json) and [the setup capability](../src-tauri/capabilities/setup.json).
- Container preparation rejects privileged modes, host devices, host networking, bind mounts, added capabilities, external volumes/networks, and unsupported compose features. Runtime inspection checks ownership, loopback binding, image identity, read-only roots, empty capabilities, no-new-privileges, limits, mounts, routes, and IPv6 state.
- Runtime processes use argument arrays rather than a shell, bound execution time, terminate child process groups, and do not expose command output in public errors.
- Runtime tool archives reject traversal and links, impose count/size bounds, verify every file, and install privately with restrictive Unix modes.
- Runtime images and update metadata are bound to hashes and immutable identities. Container metadata uses strict Ed25519 verification and monotonic sequences; the native updater requires signed version metadata.
- The public macOS application passed strict code-signature validation and Gatekeeper assessment as a notarized Developer ID application. Its updater artifact signature verified against the configured public key.
- GitHub Actions use commit-SHA-pinned actions and read-only permissions by default. Workflows using release secrets or self-hosted runners are manual dispatches rather than pull-request workflows. The publication job scopes write permissions to the final channel job.
- `.env`, `.credentials`, key directories, generated release resources, build output, and test evidence are ignored by [`.gitignore`](../.gitignore). No real credential format was found in reachable history; the only URL-credential match was an intentional invalid-input test using the reserved `.invalid` domain.

## Verification evidence

Executed on macOS arm64 on December 18, 2026:

| Check                                                             | Outcome                                                                                                                 |
| ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Reachable Git history and sensitive-filename review               | Passed; no real committed credential found                                                                              |
| Comparison of local secret-file hashes with unreachable Git blobs | Failed local hygiene; private key copies found only as unreachable objects                                              |
| GitHub repository/release metadata inspection                     | Repository confirmed public; version 1.0.0 assets public                                                                |
| `pnpm audit --prod --audit-level low`                             | Passed; no production npm advisory reported                                                                             |
| `pnpm audit --audit-level low`                                    | Failed; one critical Vite advisory                                                                                      |
| `cargo audit --file Cargo.lock` using cargo-audit 0.23.0          | Failed; six vulnerabilities and eleven warnings                                                                         |
| `pnpm test`                                                       | Passed; 10 frontend tests and 18 Rust tests; one real-Podman test ignored by its declared requirement                   |
| Focused Rust policy/process/tool tests                            | Passed; 17 tests                                                                                                        |
| `pnpm docs:check` before this report                              | Passed                                                                                                                  |
| macOS `codesign --verify --deep --strict`                         | Passed                                                                                                                  |
| macOS Gatekeeper `spctl --assess`                                 | Passed; notarized Developer ID                                                                                          |
| Native updater signature verification                             | Passed                                                                                                                  |
| Built application secret-value comparison                         | No configured signing password/key value found in the app bundle                                                        |
| Bundled OCI filename and credential-format scan                   | No project credential confirmed; matches were third-party documentation, SDK examples, or binary string false positives |

## Remediation order

1. Restrict access to the local checkout, rotate the locally exposed credentials/signing keys, and correct secret-file permissions.
2. Remove the private-network exceptions and correct public documentation claims about containment.
3. Patch all actionable RustSec and npm advisories, regenerate both lockfiles, and add advisory gates to CI.
4. Rebuild and verify the complete application and OCI artifacts, then sign/notarize and publish a replacement release.
5. Scrub unnecessary personal and host-specific material from the maintained tree and add public security policy/governance files.
6. Complete real Podman, native WebView, installer, and clean-machine acceptance on every supported platform before describing the release as generally supported.

## Residual limitations

Passing tests, signatures, and source review do not establish that the bundled Harness image is free of application-level vulnerabilities. Its complete dependency graph and agent/tool behavior require a separate review in the sandbox source repository. Runtime behavior was directly evidenced only on macOS arm64; Windows, Linux, x64, clean-machine provisioning, and adversarial network testing remain unverified for this review.
