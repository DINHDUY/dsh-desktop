# Configuration

Configure local development through a root `.env` file copied from [.env.example](../.env.example). Most fields are only needed for release builds and publication. Keep `.env` and private signing keys outside version control; public verification keys are bundled into the app.

Examples below use fictional owners, URLs and keys. Replace angle-bracket placeholders with actual values before running commands. Run commands from the repository root with the [pinned toolchain](../README.md).

## Local development and tests

For an Apple Silicon Mac with the sibling sandbox image and the network-guard image (`podman build -f guard/Containerfile guard` from this repository) already built, and a running supported Podman machine:

```dotenv
DSH_DEVELOPMENT=1
DSH_IMAGE_PLATFORM=linux/arm64
DSH_DEVELOPMENT_IMAGE=localhost/deepseek-harness:latest
DSH_DEVELOPMENT_GUARD_IMAGE=localhost/deepseek-sandbox-guard:latest

DSH_PODMAN_CONNECTION=podman-machine-default

DSH_TEST_CONNECTION=podman-machine-default
DSH_TEST_PODMAN=/opt/homebrew/bin/podman
DSH_TEST_PROVIDER=/opt/homebrew/bin/podman-compose
```

| Variable                               | Purpose                                                                                                                      |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `DSH_DEVELOPMENT`                      | `1` permits local development images. Use `0` for production releases.                                                       |
| `DSH_IMAGE_PLATFORM`                   | `linux/arm64` for ARM64, including Apple Silicon; `linux/amd64` for Intel/AMD x64. Containers use Linux on every desktop OS. |
| `DSH_DEVELOPMENT_IMAGE`                | Image already present in Podman. Blank uses the sibling compose's image.                                                     |
| `DSH_DEVELOPMENT_GUARD_IMAGE`          | Network-guard image already present in Podman (`podman build -f guard/Containerfile guard`). Blank uses the compose's image. |
| `DSH_PODMAN_CONNECTION`                | Podman connection used when preparing image archives.                                                                        |
| `DSH_TEST_CONNECTION`                  | Connection used by real Podman/native tests. Blank selects rootless local Podman on Linux.                                   |
| `DSH_TEST_PODMAN`, `DSH_TEST_PROVIDER` | Executable paths. Blank searches `PATH`. Native tests can use a packaged helper without a globally installed provider.       |
| `DSH_TEST_TOOLS_ARCHIVE`               | Optional absolute path to a helper tar, such as `/absolute/path/tools-macos-aarch64.tar`, verified before installation.      |

Find your available connection names with `podman system connection list`. The build/test connection does not select the desktop app's machine. macOS and Windows app startup use a dedicated app-owned machine and require the runtime delivery configuration below.

On macOS, the Podman integration test also requires the selected test machine to already share the user's home directory; it tests folder changes without migrating or stopping that machine.

Resource, runtime and release package scripts load `.env` automatically through Node. The Makefile forwards the existing package scripts; it does not globally load `.env`. Real tests read exported process variables, and the Tauri build process needs exported signing variables. The app reads generated resource JSON rather than `.env` directly.

On macOS/Linux, export your configured `.env` before tests or signed builds. Quote values containing spaces and keep the file compatible with shell assignment syntax:

```sh
set -a
. ./.env
set +a

make resources-prepare
make test-podman
make test-native
```

On Windows, set the corresponding process environment variables in your shell or runner. GitHub workflows explicitly supply their configured variables and secrets. See [README](../README.md) for prerequisites and [Makefile](../Makefile) for command shortcuts.

## Network isolation

The sandbox network is configurable from the setup window's **Settings** tab, in the **Network isolation** section; there is no environment-variable override. The protected blocked baseline (private, link-local and carrier-grade ranges) is compiled into the controller, is verified as an effective route set after every start, and cannot be removed. On top of the baseline you can:

- add up to 16 additional blackhole CIDRs (canonical IPv4, network address only);
- allow up to 32 individual private hosts as `/32` gateway-routed exceptions, each with an optional display label;
- except up to 4 individual shared carrier-NAT hosts (the small "Shared tailnet / carrier-NAT hosts" list) from the protected `100.64.0.0/10` blackhole, also as `/32` gateway routes with optional labels.

Hostnames, non-`/32` prefixes, ranges covering the app's own subnet and special-purpose addresses (loopback, unspecified, multicast, broadcast, link-local, the app subnet) are rejected, and the two host channels are separated: CGNAT addresses are refused by the private list and private addresses by the shared list. Because the CGNAT range `100.64.0.0/10` — which includes Tailscale `100.x.y.z` addresses — is shared with ISP and overlay infrastructure, only the narrow per-address exceptions are allowed there; the `/10` blackhole itself can never be removed. Treat tailnet peers as trusted LAN devices before excepting one; exposing or proxying the service on an allowed private address remains the tighter option. The settings UI applies the same channel and address-class rejections inline before an entry can be added. Allowed hosts are reachable by every process and agent command running inside the sandbox; keep routers, storage administration and credential services off the list. Saving a policy never touches a running network: the desktop shows a restart-required notice and the change applies only at the next start or explicit restart. The desired and last-verified-applied policies are persisted in `settings.json` (`network_policy`, `applied_network`); a missing value means unknown until the next verified launch.

## Setup window progress, logs and data mount

While the sandbox starts, the setup window shows the current activity and step-based progress. **Startup details** expands the lifecycle steps; **Technical details** contains the live diagnostic and container log feed. Log lines pass through controller redaction so startup tokens never reach the interface. Pausing or clearing the view does not pause startup or remove persistent sessions. When the sandbox is ready, closing the window minimizes it to the system tray — reopen it from the tray icon or quit the app (which also stops the sandbox) from the tray menu.

The setup window offers specific recovery actions when these conditions are detected:

| Condition                                          | Action                                                                                                                                                 |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Podman installation needs authorization            | **Continue installation** retries discovery after the OS installer is completed.                                                                       |
| The compose helper cannot be resolved              | **Install compose helper** retries discovery and helper resolution.                                                                                    |
| Another Podman machine holds the available VM slot | **Stop the other Podman machine** attempts to stop running non-owned machines, then retries discovery. This explicit action can pause other workloads. |

Other failures remain visible with retry and diagnostic details. Recovery does not automatically stop other machines.

The **Settings** tab exposes optional read-write host-folder mappings in the sandbox. The table has a row for `/data` and each named `/mnt/<name>` mapping, with local folder, status, mount and unmount controls. Enter an absolute path or choose a folder, then select the mount icon; edit an existing row to replace its folder. Use the new-mapping row to add up to 32 named folders, each with a unique name starting with an ASCII letter or digit and containing at most 64 letters, digits, dots, underscores or hyphens. Icons have tooltips describing their actions. An unsaved edit shows the saved and currently active paths; a pending replacement or removal shows the currently active path. When a saved mapping differs from the running container, a notice above the table offers the restart icon to apply it; saving alone does not interrupt a running sandbox. If the sandbox is stopped, saved changes apply at its next start. By default nothing is mapped and the container keeps its own persistent session volume. Each mapping must be an existing absolute local directory; protected system directories and network shares are refused. On macOS, each folder must be inside the user's home directory; the app safely migrates its session volume to a Podman machine with the required home share and retains the previous machine. Restored session-volume roots use the sandbox image's `dshuser` UID and GID (10001); archive contents retain their own ownership. Windows drive paths are translated to the WSL mount path. Linux uses local rootless Podman directly. The legacy folder remains in `settings.json` (`data_mount`); named mappings use `named_mounts`, with applied counterparts recording the last verified launch.

Dependency advisories are gated by `pnpm audit` (`scripts/audit.mjs` plus `audit-policy.json`); any known vulnerability fails the gate, and each policy entry names a maintained transitive dependency with rationale and follow-up. The same entrypoint runs in CI.

## Release destinations and image identity

```dotenv
DSH_DEVELOPMENT=0

DSH_GITHUB_OWNER=example-org
DSH_GITHUB_REPOSITORY=deepseek-sandbox-desktop

DSH_IMAGE_NAME=deepseek-sandbox
DSH_IMAGE_REPOSITORY="ghcr.io/example-org/deepseek-sandbox@sha256:<actual-64-hex-digest>"

DSH_SANDBOX_REPOSITORY=example-org/deepseek-sandbox
DSH_SANDBOX_REVISION="<actual-40-character-git-commit>"

DSH_CONTAINER_VERSION=release-1
DSH_RELEASE_SEQUENCE=1

DSH_CONTAINER_UPDATE_URL=https://example-org.github.io/deepseek-sandbox-desktop/container-channel.json
DSH_NATIVE_UPDATE_URL=https://example-org.github.io/deepseek-sandbox-desktop/native-channel.json
```

| Variable                   | Required value                                                                                                                    |
| -------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `DSH_GITHUB_OWNER`         | GitHub username or organization.                                                                                                  |
| `DSH_GITHUB_REPOSITORY`    | Destination repository name without the owner prefix.                                                                             |
| `DSH_IMAGE_NAME`           | GHCR image name used by the release workflow.                                                                                     |
| `DSH_IMAGE_REPOSITORY`     | Full immutable GHCR reference with the actual Linux platform manifest digest. Production rejects mutable tags such as `:latest`.  |
| `DSH_SANDBOX_REPOSITORY`   | Source repository in `owner/repository` format, containing the sandbox Containerfile and compose. Used by CI.                     |
| `DSH_SANDBOX_REVISION`     | Exact 40-character source commit used by CI.                                                                                      |
| `DSH_CONTAINER_VERSION`    | Container release identifier, such as `release-1`. Lowercase letters, digits, hyphens and underscores are accepted; dots are not. |
| `DSH_RELEASE_SEQUENCE`     | Positive integer that increases with each container release: `1`, `2`, `3` and onward.                                            |
| `DSH_CONTAINER_UPDATE_URL` | Actual HTTPS location of the signed container update feed.                                                                        |
| `DSH_NATIVE_UPDATE_URL`    | Actual HTTPS location of the native updater feed.                                                                                 |

Prepare separate `linux/arm64` and `linux/amd64` image archives from the same source revision, with the corresponding actual platform digests. Production containers currently require public GHCR access. The desktop version comes from the package/Cargo/Tauri manifests and is verified coherent by `pnpm version:check`; `DSH_CONTAINER_VERSION` names the filesystem-safe container release identifier and never changes the desktop version. Optionally pin `DSH_SANDBOX_COMPOSE_SHA256` so the release descriptor refuses any sandbox checkout whose compose file differs.

## Runtime provisioning

Point to a trusted delivery JSON file for your native platform:

```dotenv
DSH_RUNTIME_MANIFEST_FILE=./runtime-macos-arm64.json
```

The [starter manifest](../runtime-macos-arm64.json) contains explicit URL/checksum placeholders for a complete tools bundle and a compatible machine image. Replace them with verified artifact values and adjust the example filenames to match the selected distributions before running `make runtime-configure`. The configuration gate rejects unfinished placeholders.

The file can use this structure:

```json
{
  "tools": {
    "url": "https://downloads.example.org/tools-macos-aarch64.tar",
    "sha256": "<actual-64-lowercase-hex-sha256>",
    "filename": "tools-macos-aarch64.tar"
  },
  "machine": {
    "url": "https://downloads.example.org/machine-macos-aarch64.raw.zst",
    "sha256": "<actual-64-lowercase-hex-sha256>",
    "filename": "machine-macos-aarch64.raw.zst"
  }
}
```

This illustrates the schema, not an available download. Each artifact needs a real HTTPS URL, its actual trusted lowercase SHA-256 and a simple filename without directory components. The `tools` archive must contain the complete native Podman distribution and standalone provider when it supplies both components. Alternatively, configure separate `podman` and `provider` artifacts. macOS/Windows also require a compatible `machine` image; Linux uses rootless local Podman.

Apply the delivery configuration with `make runtime-configure`, which writes `resources/runtime.json`. Once runtime delivery and image resources are prepared, `make dev` opens the development app. Existing compatible installations are reused; the app verifies downloads and private tool files before execution.

`DSH_PODMAN_BUNDLE_DIRECTORY` is optional and used by `make runtime-prepare`. It points to a complete native distribution containing `bin/podman` (`bin/podman.exe` on Windows), supporting binaries and `NOTICE.txt`, for example `/absolute/path/verified-podman-distribution`. It is not simply the path to your installed Podman executable. Blank builds only the standalone compose/Python helper.

The five `DSH_RUNTIME_*` fields are mainly GitHub variables containing the full delivery JSON, rather than file paths. Use the single `DSH_RUNTIME_MANIFEST_FILE` for a local platform:

| GitHub variable             | `DSH_NATIVE_TARGET` | Image platform |
| --------------------------- | ------------------- | -------------- |
| `DSH_RUNTIME_MACOS_ARM64`   | `darwin-aarch64`    | `linux/arm64`  |
| `DSH_RUNTIME_MACOS_AMD64`   | `darwin-x86_64`     | `linux/amd64`  |
| `DSH_RUNTIME_WINDOWS_AMD64` | `windows-x86_64`    | `linux/amd64`  |
| `DSH_RUNTIME_LINUX_ARM64`   | `linux-aarch64`     | `linux/arm64`  |
| `DSH_RUNTIME_LINUX_AMD64`   | `linux-x86_64`      | `linux/amd64`  |

## Signing and native artifacts

Container metadata and native updater artifacts use separate signing key pairs with different formats:

| Variable                             | Required value or example                                                                                                                                                       |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `DSH_CONTAINER_SIGNING_KEY_FILE`     | `/absolute/private/container-signing.pem`: PEM Ed25519 private key used to sign container metadata locally.                                                                     |
| `DSH_CONTAINER_PUBLIC_KEY`           | Matching raw 32-byte Ed25519 public key encoded as Base64.                                                                                                                      |
| `TAURI_SIGNING_PRIVATE_KEY`          | Private updater-key contents or an absolute path to the Tauri-generated private key file.                                                                                       |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password protecting the Tauri key, if one was set; otherwise blank.                                                                                                             |
| `DSH_NATIVE_PUBLIC_KEY`              | Contents of the Tauri-generated `.pub` file. This is not the container public key.                                                                                              |
| `DSH_NATIVE_TARGET`                  | Native target from the platform table, used when collecting artifacts.                                                                                                          |
| `DSH_NATIVE_ASSET_BASE_URL`          | Optional override, such as `https://github.com/example-org/deepseek-sandbox-desktop/releases/download/v0.1.0`. Blank uses the configured GitHub repository and desktop version. |

For a signed macOS release, also configure the installed Developer ID certificate and Apple notarization credentials:

```dotenv
APPLE_SIGNING_IDENTITY="Developer ID Application: Example Company (ABCDE12345)"
APPLE_ID=developer@example.org
APPLE_PASSWORD="<Apple-app-specific-password>"
APPLE_TEAM_ID=ABCDE12345
```

`APPLE_SIGNING_IDENTITY` names the installed signing certificate. `APPLE_ID` is the Apple account, `APPLE_PASSWORD` is its app-specific notarization password, and `APPLE_TEAM_ID` is the developer team identifier. The identity text must match your actual certificate.

`DSH_WINDOWS_SIGN_COMMAND` only affects Windows builds. When set, it must invoke the signing tool configured on that runner; reference runner-provided signing credentials rather than placing passwords inside a public command variable. When it is empty or unset, the Windows installer publishes **unsigned** (SmartScreen warning) so macOS/Linux can release while Windows Authenticode signing is postponed; set the variable once a signing provider is configured.

After exporting your actual local signing/configuration variables, `make build-installer` verifies resources and release prerequisites, then runs Tauri packaging. The publication and metadata scripts live in [scripts/release.mjs](../scripts/release.mjs).

Signing secrets may also live in a git-ignored `.credentials` file at the repository root. Every `pnpm` script and the Tauri build load `.env` first and then `.credentials`, so values there override `.env` without exporting anything (`make build-installer` works the same). Keys use `KEY=value` lines; quote values containing spaces. Populate `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` and `TAURI_SIGNING_PRIVATE_KEY` there to build signed installers; Tauri notarizes the bundle automatically when `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID` are set, and staples the notarization ticket so the app runs on other machines. Keep secrets out of `.env` and version control.

With `DSH_DEVELOPMENT=1` and a locally prepared development image manifest, `make build-installer` skips the signed-release prerequisites (GHCR images, update channels and platform signing inputs) and builds a local development installer with updater artifacts disabled. Such installers are unsigned unless `APPLE_SIGNING_IDENTITY` is set (in `.env` or `.credentials`), and they are not publication-ready. Unset `DSH_DEVELOPMENT` to run the full release gates.

## GitHub variables and secrets

The release workflow reads one immutable release descriptor prepared on every dispatch. Public release metadata is repository-level GitHub Variables: `DSH_GITHUB_OWNER`, `DSH_GITHUB_REPOSITORY`, `DSH_IMAGE_NAME`, `DSH_SANDBOX_REPOSITORY`, `DSH_SANDBOX_REVISION`, optionally `DSH_SANDBOX_COMPOSE_SHA256`, the runtime delivery JSON variables for each selected target, the update URLs, both public verification keys and `DSH_RELEASE_SEQUENCE`. A complete release still requires all five `DSH_RUNTIME_*` variables. The dispatch inputs `native_version`, `container_version` and `publish` select the release versions and whether anything becomes public.

`native_scope` temporarily selects which installers are built. `macos-arm64` is the current default and suspends Windows, Linux and macOS Intel. `macos` adds the Intel DMG once `DSH_RUNTIME_MACOS_AMD64` exists. `all` restores every target. Suspended targets are recorded on the descriptor and are not treated as successful or cancelled evidence. A partial release can publish its selected GitHub Release assets, including the macOS DMG, but it does not deploy update channels. `require_acceptance` must stay true for `all`; the temporary macOS DMG path defaults it to false because no Podman acceptance runner is registered. That skipped job is not acceptance evidence.

Runner selections are separate variables so hosted-versus-managed routing changes without editing workflows: `DSH_IMAGE_RUNNER_AMD64`, `DSH_IMAGE_RUNNER_ARM64`, `DSH_BUILD_MACOS_ARM64_RUNNER`, `DSH_BUILD_MACOS_AMD64_RUNNER`, `DSH_BUILD_WINDOWS_AMD64_RUNNER`, `DSH_BUILD_LINUX_AMD64_RUNNER`, `DSH_BUILD_LINUX_ARM64_RUNNER`, plus the acceptance machine labels `DSH_ACCEPTANCE_MACOS_ARM64_RUNNER`, `DSH_ACCEPTANCE_MACOS_AMD64_RUNNER`, `DSH_ACCEPTANCE_WINDOWS_AMD64_RUNNER` and `DSH_ACCEPTANCE_ENVIRONMENT`. Record real Podman and headless-Tauri feasibility from the `Linux runner feasibility` workflow before trusting hosted Linux runners; route image and acceptance jobs to managed machines through those variables when it fails. Local absolute paths are not portable CI configuration.

Two protected GitHub Environments carry credentials. `release-signing` (candidate builds) expects:

- `TAURI_SIGNING_PRIVATE_KEY` and, when used, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- `APPLE_CERTIFICATE` (Base64 Developer ID `.p12`), `APPLE_CERTIFICATE_PASSWORD` and `KEYCHAIN_PASSWORD` for the temporary hosted build keychain; `APPLE_ID`/`APPLE_PASSWORD` (app-specific) and the non-secret `DSH_APPLE_SIGNING_IDENTITY`/`DSH_APPLE_TEAM_ID` variables for notarization.
- `DSH_CONTAINER_SIGNING_KEY`: not consumed by builds; it lives on `release-production`.

`release-production` (publication only) expects `DSH_CONTAINER_SIGNING_KEY` (PEM contents; CI creates a temporary private file and removes it afterward) and receives `GITHUB_TOKEN` automatically for GHCR and GitHub Release publication. Windows Authenticode signing uses the `DSH_WINDOWS_SIGN_COMMAND` variable against a configured signing key. Prefer an HSM- or Key Vault-backed certificate with OIDC over committing a PFX.

Rehearsal mode dispatches with `publish: false`: preparation, image builds, signing, acceptance and verification still run end to end, but no GitHub Release is created and Pages is not deployed, so installed clients keep the previous coherent channels. Run a full rehearsal, review the descriptor, candidate records and acceptance evidence, then dispatch again with `publish: true` under the protected environment approval.

Filling these fields supplies configuration; release preparation still requires real verified artifacts and the documented platform checks.
