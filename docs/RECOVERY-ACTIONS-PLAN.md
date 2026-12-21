# First-run recovery plan: one-click runtime remediation

The flash screen (setup window) currently ends in a dead-end error when the
target machine lacks a complete Podman runtime. On a first macOS run without
Podman installed, discovery downloads the verified installer, hands it to
`open`, and fails with `authorization_required` ("Complete the Podman
installer authorization, then retry"); a missing or incompatible compose
helper fails with `provider_version` ("Install the supported podman-compose
1.6.0 helper, then retry"); and a Podman connection problem fails with
generic `runtime_command`/`executable` errors while the machine may hold the
only active VM slot. This plan adds one recovery button per condition, so each
failure is actionable with a single click. No other feature or system part
changes.

## Failure conditions and the matching action

| Condition (stable failure code)                                                                                                                                                | Button                          | Click runs                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Podman binary absent; the verified package was downloaded and handed to the OS installer (`authorization_required` from the macOS `.pkg` flow)                                 | "Install Podman"                | Re-runs `discover`; the existing path finds the (now installed) Podman and continues setup                                                               |
| Compose helper unresolvable (`provider_missing`, a new distinct code: the delivery cannot provide the helper, or it stayed incompatible after the verified download)           | "Install compose helper"        | Clears the cached runner and re-runs `discover`, which re-resolves the helper from the verified delivery (download, checksum verification, installation) |
| App machine cannot start or be contacted because a foreign Podman machine holds the single VM slot (`connection_busy`, a new code mapped from the machine-start/info failures) | "Stop the other Podman machine" | Lists machines read-only, runs a bounded `machine stop <name>` for every running machine the app does **not** own, then re-runs `discover`               |

## Design decisions

1. **Reactions to existing failures, not new detection paths.** The setup UI
   already renders every controller error through `Status.failure`
   ({code, message}) and `operationFailure`. The button is derived purely from
   the failure code — no new polling, no state machine changes.
2. **Recovery commands are narrow and re-enter existing code paths.** They do
   not duplicate discovery, machine creation or image logic; they either
   re-enter `discover` or perform exactly one bounded `machine stop`.
3. **Stop targets are ownership-filtered.** The app owns
   `machine.json` (`name`+`owner`, written by `discover`) and only ever
   connects to its own machine. "Stop the other machines" stops the
   app-named machine list minus the owned machine; it never touches a machine
   the app owns, and never removes, inspects deeply, or reconfigures anything.
   Only non-owned machines are named, keeping the product invariant that the
   app cleans up only resources it owns (the user's explicit click on foreign
   machines is the authorization).
4. **The connection error classification stays server-side.** `Runner` gains
   the machine name it was assigned (it is `None` on the pre-machine path), so
   `process.rs` can recognize `machine start`/`machine info`-class failures on
   Apple Virtualization and map them to a distinct stable code instead of the
   current generic `runtime_command`. The UI never parses stderr; public error
   messages remain free of runtime output.

## Changes by component

### Controller: `crates/controller/src/runtime.rs`, `lifecycle.rs`

- `resolve_provider`: the "helper could not be resolved at all" outcome is a
  distinct `provider_missing` code (unchanged `provider_version` stays for an
  incompatible installed helper elsewhere). Messages stay static; no runtime
  output is embedded.
- New `pub async fn recover_connection(store, resources, owner, cancel)`:
  discovers the Podman binary read-only (no delivery needed), lists machines,
  and runs a bounded `machine stop <name>` (120s each, independent errors)
  for every running machine whose name differs from `machine_name(owner)`.
  No machine the app owns is ever stopped.
- The app machine's `machine start` and post-start `info` failures in
  `discover` are mapped through `connection_blocked` to the stable code
  `connection_busy` ("Another Podman machine is holding the only available
  virtual machine slot…") when they are generic command/time failures; every
  other error keeps today's code. The UI never parses stderr.
- New `Controller::recover(RecoveryKind)` (`PodmanInstall`, `HelperInstall`,
  `StopMachine`): serializes under the existing controller lock, re-enters
  `discover` (clearing the cached runner for the helper kind), and on success
  marks the Podman step done and returns to the idle phase so the normal
  Start button resumes the full setup flow without duplicating it.

### Tauri surface: `src-tauri/src/main.rs`, `build.rs`, `capabilities/setup.json`

- One new command `recover_runtime(kind, window, state)` with `kind` ∈
  {"podman_install", "helper_install", "stop_machine"}, validated with a
  deny-unknown enum (structured input only, mirroring the network-policy
  command's posture). It:
  - acquires the controller lock exactly like `run_start` (single owner, no
    parallel mutation), sets `Phase::Provisioning` and publishes a snapshot;
  - dispatches to the corresponding controller function (new small wrappers
    in `lifecycle.rs` that call the runtime helpers above);
  - returns `Ok(())` and lets the UI's existing `refresh()` pick up the new
    status; on error, the existing failure rendering shows the message.
- Register the command name in `src-tauri/build.rs`, regenerate
  `src-tauri/permissions/autogenerated/recover_runtime.toml` via the existing
  Tauri build, add `"allow-recover-runtime"` to `capabilities/setup.json`.
  The command exists in the same setup-window capability only; the product
  WebView keeps no shell or command surface (native command invariant).

### Setup UI: `src/main.ts`, `src/copy.ts`

- New constant map from failure code to action: `setup_required`/
  `authorization_required` (only while the Podman install flow applies) →
  "Install Podman"; `provider_missing`/`provider_version` → "Install compose
  helper"; `connection_busy` → "Stop the other Podman machine".
- Render one button inside the existing `#error` alert region (new child, no
  layout change elsewhere), disabled while `pending` is true, hidden when the
  failure code has no action. Clicking invokes `recover_runtime` through the
  existing `command()` plumbing; the normal step list and progress then drive
  the rest of the flow.

## Tests and verification (per AGENTS.md: real Podman on this platform)

- Unit (vitest): code → action mapping in the UI model, button visibility and
  disabled state; no mapping for unrelated codes.
- Unit (cargo): `provider_missing` vs `provider_required` distinction; the
  stop-target filtering helper given a machine-list fixture (own machine and
  foreign machines present); existing `crates/controller/tests/runtime.rs`
  and `podman.rs` suites stay green.
- Native smoke (`scripts/native-smoke.mjs`, real Podman, app-owned machine):
  - helper-install path with PATH stripped of `podman-compose`: the recovery
    command installs the pinned helper from a local checksum-locked artifact
    and startup proceeds;
  - stop-foreign path: with a foreign app-managed test machine started first,
    the recovery stops it and the app machine starts (this reproduces the
    reported failure: on Apple Virtualization only one VM runs at a time);
  - teardown removes every test-owned machine and resource, including on
    failure.
- Manual acceptance on this macOS ARM64 machine: simulate each condition
  (uninstall/disable Podman discovery, rename the helper off PATH, occupy the
  VM slot with a foreign machine) and confirm each button recovers with one
  click, and that no other setup, settings or product behavior changes.
- Full repo checks (`pnpm check`, lint incl. clippy, docs:check) before handoff.

## Out of scope (explicit)

- No changes to firewall, isolation, policy, updates, tray, or the product
  WebView; no new capabilities beyond the setup window.
- No automatic recovery attempts, background retries, or telemetry.
- No changes to the delivery manifests, resources layout, or workflows.
