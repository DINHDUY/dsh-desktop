# Remaining requirements and acceptance

The desktop implementation exists, but implementation and browser tests do not establish release readiness on all platforms. This document retains product requirements and outstanding or unverified acceptance; it is not evidence that a check passed. See [configuration](CONFIGURATION.md) for operation.

## Product requirements

- Support macOS, Windows and Linux with verified, compatible Podman, compose-provider and, where needed, machine-image delivery. Automate supported setup and resume after required authorization or reboot. Preserve unrelated installations and workloads.
- Use the sibling sandbox compose as the build source and packaged resources at runtime. Select the Podman-compatible compose provider explicitly, preserve resource and network isolation, and fail closed when effective restrictions cannot be verified.
- Bundle matching-architecture image archives for every required service. Start from verified local images when available; verify coherent signed update metadata and stage updates without disturbing a running session.
- Check for updates at startup and periodically, with a configurable initial six-hour interval, jitter, conditional requests and bounded retries. Retain active and previous usable releases within the cache budget and report insufficient space before disturbing either.
- Open the existing authenticated loopback UI in the product WebView without exposing native commands, a shell or the Podman socket. Never persist or disclose startup tokens in diagnostics.
- Separate disposable caches from persistent sessions. Clean up only owned resources. Before migrations, back up data consistently; on failed activation, restore compatible data with the previous image and retain failed data for recovery.
- Serialize lifecycle operations, preserve sessions across restart and upgrade, and expose actionable failures and cancellation without silently creating empty replacement volumes.

## Runtime and platform acceptance

- Verify complete runtime distributions, standalone providers, machine images, licensing and trusted downloads for each target, including an independently supported macOS x86_64 Podman distribution. Confirm Linux rootless prerequisites and the Windows WSL2/virtualization setup and resumption paths.
- Exercise real Podman on each supported OS for image import, isolation, loopback authentication, compose behavior, port conflicts, concurrent launches, folder sharing, VM restarts, cancellation, teardown and data restoration. Use isolated, owned test resources and verify cleanup.
- Verify installation and operation on clean macOS, Windows and Linux machines with and without existing Podman: authorization and reboot recovery, offline startup, interrupted and invalid downloads, low disk space, interrupted GHCR access, multi-service staging and failed activation with data-first rollback.
- Exercise the actual Tauri application and built installers on their native platforms, including native-command denial from container content, navigation, focus, file interactions, WebSocket reconnects and a real model flow with an authorized dedicated credential. Browser mocks and cross-platform compilation are not substitutes.
- Verify startup recovery actions in the native UI on applicable platforms, including cancellation and failures. The action to stop other Podman machines must remain explicit and warn that other workloads may be paused.
- Verify signed installed-app updates, image architecture matching, compatible session migration and rollback, and uninstall guidance without deleting unrelated resources.
- Confirm intended window-close and background behavior: the original proposal called for stopping owned containers by default, while the current documented behavior hides a ready window to the tray.

## Release readiness

Do not publish without separate authorization and current evidence.

- Provision and validate the five target deliveries, signing inputs, protected environments and acceptance machines. Prove hosted Linux rootless Podman and headless Tauri feasibility for each architecture or use suitable managed runners.
- Bind the desktop commit, pinned sandbox source and compose checksum, release inputs, platform manifests and public keys to one credential-free immutable descriptor. Verify version coherence and that candidate records and acceptance evidence refer to that exact descriptor and commit.
- Build and verify all target artifacts and both immutable image architectures. Verify native updater signatures, container metadata signatures, artifact identities, platform signatures and notarization where applicable. Signed Windows distribution remains a requirement; the current configuration also permits unsigned Windows installers, which must not be presented as signed.
- Run real Podman and Tauri acceptance for every target and verify the actual installed or unpacked release candidates. The current [acceptance workflow](../.github/workflows/native-acceptance.yml) verifies candidate identity and payload, but its app-level native smoke uses a debug build of the exact source commit; this does not establish installed-candidate behavior.
- Fail release acceptance on missing, skipped, cancelled, stale or mismatched evidence. Rehearse preparation, build, signing, acceptance and verification without deploying live channels. Keep the prior channels available on any pre-deployment failure.
- Publish release assets before deploying a single coordinated Pages site containing both verified channels. Re-fetch the public assets and channels, check signatures and identities, compare the live site to the verified artifact, and retain the descriptor and evidence as the release record.
- A temporary `macos-arm64` or `macos` dispatch may publish only those DMGs and must leave both update channels unchanged. Suspended Windows and Linux jobs are not passing evidence, and a skipped acceptance job does not satisfy real Podman or Tauri acceptance. Restoring `all` returns the five-target gate.

## Startup experience and accessibility

- Preserve clear lifecycle state, one primary action, useful recovery guidance, session-safety messaging, accessible controls and redacted diagnostics. Keep technical steps and logs available without making raw output the default.
- Check that no idle controls flash before the first status, that each phase has a consistent headline and indicator, and that update failures do not imply a failed running session. Retain all lifecycle controls, settings, steps and diagnostics.
- Validate the current activity and actions at 760 × 660 and 360 × 480, including 200% text zoom, light and dark themes, reduced motion and WCAG 2.2 AA contrast. Verify keyboard focus and real WebView screen-reader behavior with VoiceOver, Narrator and an appropriate Linux screen reader.
- Exercise clean and warm startup, authorization, reboot-required, offline, update-ready, rollback, cancellation and stopped-container flows. Browser-only coverage cannot verify native focus or OS authorization.
- Evaluate the proposed friendly timestamped startup history and diagnostic context without exposing tokens, credentials, private policy values or bearer URLs. Do not represent these proposals as implemented without evidence.
- Observe at least five non-technical users on supported platforms. Evaluate whether at least 90% can identify the current state and next action, median recovery-action selection is under 15 seconds, and fewer than 10% open raw logs during successful startup. Confirm users do not mistake pausing or clearing the log view for pausing startup or deleting sessions, and that support can identify the failed step from redacted diagnostics.

## References

- [Tauri capabilities](https://v2.tauri.app/security/capabilities/), [resource bundling](https://v2.tauri.app/develop/resources/) and [signed updater](https://v2.tauri.app/plugin/updater/)
- [Podman compose providers](https://docs.podman.io/en/latest/markdown/podman-compose.1.html), [image archives](https://docs.podman.io/en/latest/markdown/podman-save.1.html) and [machines](https://docs.podman.io/en/latest/markdown/podman-machine-init.1.html)
- [Released-data compatibility requirements](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/session-format-status.md)
