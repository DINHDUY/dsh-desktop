# Preparing GitHub Actions for release

Step-by-step checklist of everything still required before the `Publish a coherent signed release` workflow can build, accept and publish on GitHub-hosted runners. Work the phases in order; each step states the exact input it unblocks. Verified defaults assume repository `DINHDUY/dsh-desktop`.

> **Prerequisite (authorization required):** the release-readiness changes in the
> desktop repository (rewritten `release.yml`, `native-acceptance.yml`, `pages.yml`,
> the new `runner-feasibility.yml`, `scripts/release-descriptor.mjs` and friends)
> must be committed and pushed to the default branch before any workflow-dispatch
> phase (`07`, `09`, `10`) can run — `gh workflow run` resolves workflows on the
> default branch only. Phases `02`–`06` are unaffected.

The setup itself is scripted: `.release/` contains a phase-per-step CLI
(see `.release/README.md` — local and git-ignored, so it is not checked out in CI).
Run `node .release/setup.mjs <phase>` for a dry-run and add `--apply --yes`
to execute. The manual sections below remain manual (protection reviewers,
runner registration).

## 1. Pin the sandbox source (done)

The guard-topology compose is published and verified:

- `DSH_SANDBOX_REPOSITORY` = `DINHDUY/dsh-sandbox` (the pre-rename name `DINHDUY/deepseek-harness-sandbox` still redirects to it)
- `DSH_SANDBOX_REVISION` = `9b78d648597dbe24525258454f26c598f15ca349`
- Compose SHA-256 = `e42736133a0c9076fc55ec14a9084710384483f22cf4ec69533edd64c1bc40a0`

A clean clone of that SHA reproduces the tested compose, topology and hardening, and passes the sibling repository's egress-parity check. The optional pin below makes the release fail if any checkout ever drifts.

## 2. Create the protected environments

Create three environments, then add protection rules (required reviewers for `release-signing` and `release-production`; keep the existing `github-pages` protection):

```bash
for env in release-signing release-production; do
  gh api -X PUT repos/DINHDUY/dsh-desktop/environments/"$env"
done
```

- `release-signing` gates every candidate build and holds signing material.
- `release-production` gates the single publication job.
- `github-pages` already exists and stays the one Pages writer.

## 3. Set repository variables

```bash
gh variable set DSH_GITHUB_OWNER --body DINHDUY
gh variable set DSH_GITHUB_REPOSITORY --body dsh-desktop
gh variable set DSH_IMAGE_NAME --body deepseek-sandbox        # choose the GHCR image name
gh variable set DSH_SANDBOX_REPOSITORY --body DINHDUY/dsh-sandbox
gh variable set DSH_SANDBOX_REVISION --body 9b78d648597dbe24525258454f26c598f15ca349
gh variable set DSH_SANDBOX_COMPOSE_SHA256 --body e42736133a0c9076fc55ec14a9084710384483f22cf4ec69533edd64c1bc40a0
gh variable set DSH_RELEASE_SEQUENCE --body 1                  # increases with every container release
gh variable set DSH_NATIVE_UPDATE_URL --body https://dinduy.github.io/dsh-desktop/native-channel.json
gh variable set DSH_CONTAINER_UPDATE_URL --body https://dinduy.github.io/dsh-desktop/container-channel.json
# Optional for the first release: leave DSH_WINDOWS_SIGN_COMMAND unset to
# postpone Authenticode signing (the Windows installer publishes unsigned).
# gh variable set DSH_WINDOWS_SIGN_COMMAND --body "<Authenticode sign command>"  # see phase 5
```

Adjust the Pages URLs to the real Pages site address.

## 4. Generate and store the release keys

Update-channel keys (public keys are non-secret; the private halves never leave secret storage):

```bash
# Tauri updater key (native channel)
node node_modules/@tauri-apps/cli/tauri.js signer generate --ci -w tauri-key
# Public half goes to a variable:
gh variable set DSH_NATIVE_PUBLIC_KEY --body "$(cat tauri-key.pub)"
# Private half goes to an environment secret:
gh secret set TAURI_SIGNING_PRIVATE_KEY --env release-signing < tauri-key
# If the key has a passphrase, also store it:
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release-signing

# Container metadata key (Ed25519), generated once outside CI
node -e '
const { generateKeyPairSync, createPublicKey } = require("node:crypto");
const { privateKey } = generateKeyPairSync("ed25519");
require("node:fs").writeFileSync("container-key.pem", privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600 });
console.log(Buffer.from(createPublicKey(privateKey).export({ format: "der", type: "spki" }).subarray(-32)).toString("base64"));
'
# Printed value is the public key:
gh variable set DSH_CONTAINER_PUBLIC_KEY --body "<printed-base64>"
gh secret set DSH_CONTAINER_SIGNING_KEY --env release-production < container-key.pem
```

The Tauri `.pub` file already contains the encoded public key. Do not base64-encode its contents a second time. If an earlier local setup script did so, replace the variable with the matching `.pub` file contents and verify the corresponding signing key and existing-client key compatibility before releasing.

Delete the local private files after uploading. Rotation must publish the compatible verification key before artifacts signed only by a new key become discoverable.

## 5. Provide the five runtime delivery manifests

Each `DSH_RUNTIME_*` variable holds the complete validated delivery JSON for one target (`podman` + `tools` + `machine` keys; `machine` is optional on Linux). Build the Linux/Windows/macOS-x64 variants the same way as the existing [runtime-macos-arm64.json](../runtime-macos-arm64.json): trusted HTTPS URLs, real SHA-256 checksums, safe filenames. Validate every variant locally before setting it:

The `Standalone runtime helpers` workflow builds the provider archives on hosted runners, but its Actions artifacts expire and are not stable unauthenticated download URLs for installed applications. Host the verified archives at durable public HTTPS URLs before entering their checksums in the manifests. The existing macOS ARM64 provider URL must also be checked: the historical release asset may no longer exist.

The pinned [Podman 6.1.4 release](https://github.com/containers/podman/releases/tag/v6.1.4) lists an ARM64 macOS installer but no macOS x86_64 installer. A supported Intel Podman distribution must be identified and tested before supplying the macOS x86_64 manifest; do not substitute the ARM64 binary.

```bash
DSH_RUNTIME_JSON="$(cat variants/macos-x64.json)" node -e '
import("./scripts/runtime-delivery.mjs").then(m => m.validateDelivery(JSON.parse(process.env.DSH_RUNTIME_JSON), "darwin"))'
```

Then:

```bash
gh variable set DSH_RUNTIME_MACOS_ARM64 --body "$(cat variants/macos-arm64.json)"
gh variable set DSH_RUNTIME_MACOS_AMD64 --body "$(cat variants/macos-x64.json)"
gh variable set DSH_RUNTIME_WINDOWS_AMD64 --body "$(cat variants/windows-x64.json)"
gh variable set DSH_RUNTIME_LINUX_AMD64 --body "$(cat variants/linux-x64.json)"
gh variable set DSH_RUNTIME_LINUX_ARM64 --body "$(cat variants/linux-arm64.json)"
```

Windows Authenticode: prefer an HSM- or Azure Key Vault-backed certificate with GitHub OIDC (Azure Trusted Signing works too) and point `DSH_WINDOWS_SIGN_COMMAND` at the custom sign command; only fall back to a temporary PFX import if the signing service requires it. This step is deferrable: while `DSH_WINDOWS_SIGN_COMMAND` is unset the Windows installer publishes unsigned with a SmartScreen warning, and macOS/Linux releases are unaffected.

## 6. Apple signing for hosted macOS builds

```bash
gh variable set DSH_APPLE_SIGNING_IDENTITY --body "Developer ID Application: <name> (<TEAM>ID>"
gh variable set DSH_APPLE_TEAM_ID --body <TEAM-ID>
gh secret set APPLE_CERTIFICATE --env release-signing < <(base64 -i DeveloperID.p12 | tr -d '\n')
gh secret set APPLE_CERTIFICATE_PASSWORD --env release-signing
gh secret set KEYCHAIN_PASSWORD --env release-signing
gh secret set APPLE_ID --env release-signing        # Apple ID email
gh secret set APPLE_PASSWORD --env release-signing  # app-specific password
```

The workflow decodes the certificate into a temporary keychain per build and deletes it unconditionally.

## 7. Prove hosted Linux runners

Run the `Linux runner feasibility` workflow (`workflow_dispatch`) on both `ubuntu-24.04` and `ubuntu-24.04-arm` and record each outcome. Only when both pass may the image builds and Linux acceptance stay on hosted runners. If either fails, set:

```bash
gh variable set DSH_IMAGE_RUNNER_AMD64 --body <managed-linux-x64-label>
gh variable set DSH_IMAGE_RUNNER_ARM64 --body <managed-linux-arm64-label>
gh variable set DSH_BUILD_LINUX_AMD64_RUNNER --body <managed-linux-x64-label>
gh variable set DSH_BUILD_LINUX_ARM64_RUNNER --body <managed-linux-arm64-label>
gh variable set DSH_ACCEPTANCE_MACOS_*_RUNNER / DSH_ACCEPTANCE_WINDOWS_AMD64_RUNNER --body <labels>
gh variable set DSH_ACCEPTANCE_ENVIRONMENT --body <acceptance-environment>   # optional, scopes DSH_TEST_* variables
```

Hosted acceptance runners additionally need rootless Podman and a headless display path (Xvfb plus the WebKitGTK runtime) for the real Tauri application; the workflow installs the Podman toolchain automatically.

## 8. Register the acceptance machines

macOS acceptance needs dedicated or managed bare-metal Macs that expose Apple's virtualization facilities to Podman (hosted ARM64 runners cannot); Windows acceptance needs a host or VM where WSL2/Hyper-V nested virtualization and a Podman machine are proven. For each machine:

1. Register a self-hosted runner with a stable label.
2. Set `DSH_ACCEPTANCE_MACOS_ARM64_RUNNER`, `DSH_ACCEPTANCE_MACOS_AMD64_RUNNER` or `DSH_ACCEPTANCE_WINDOWS_AMD64_RUNNER` to that label.
3. Put the runner's `podman`/`podman-compose` paths and connection name in `DSH_TEST_PODMAN`, `DSH_TEST_PROVIDER` and `DSH_TEST_CONNECTION` variables (scoped to the acceptance environment if one is set).
4. Run `Real native acceptance` via manual dispatch with the pinned sandbox repository and revision and confirm it passes end to end, including cleanup of its own images.

## 9. Rehearse without publishing

To build candidates before acceptance machines are available, dispatch `Publish a coherent signed release` with `build_only: true`, `publish: false`, the current manifest `native_version`, and a filesystem-safe `container_version` such as `release-1`. Download the `candidates-*` artifacts from that workflow run. They are **unaccepted candidates**, not approved releases. The workflow does not create a GitHub Release or deploy update channels, but its image build does push staged image tags and digests to GHCR. All five runtime manifests and the normal signing credentials are still required.

This mode does not produce acceptance evidence and cannot be combined with `publish: true`. Once acceptance machines are available, run the normal workflow again with `build_only: false`: it rebuilds candidates and tests the candidates from that same run before publication. A manually dispatched acceptance diagnostic does not authorize publication of earlier build-only artifacts.

For a full rehearsal, dispatch `Publish a coherent signed release` with `build_only: false`, `publish: false`, `native_version` equal to the manifest version (currently `1.0.1`; bump via one coherent operation — `pnpm version:check` enforces it), and `container_version` `release-1`. The rehearsal must produce, without touching the live channels:

- the immutable descriptor (review its SHA-256 and contents),
- immutable GHCR digests for both Linux architectures,
- five signed candidates with passing records,
- five passing acceptance matrices with evidence,
- generated native and container channels assembled into the Pages site artifact.

A failure at any stage must leave the previous channels untouched.

## 10. Publish

Dispatch again with identical version inputs, `build_only: false`, and `publish: true`. Approve the `release-signing` and `release-production` environment prompts. The workflow then verifies every candidate record, publishes the GitHub Release assets, re-verifies them from their public URLs, deploys the Pages site exactly once, and compares the live site byte-for-byte. Retain the run, descriptor identity and acceptance evidence as the release record.

## 11. Post-publication confirmation

From an uncredentialed client, confirm the installed-app update path: fetch both live channel files over HTTPS, verify the native signatures against the published public key, and confirm an installed previous version sees the new coherent update.

## Notes

- Runner-selection variables (phase 7) let any hosted label be swapped for a managed machine without editing workflows.
- Never store bearer URLs, launch tokens or private keys in variables, descriptor inputs, logs or this document's values.
- The `checks` workflow already compiles and unit-tests all five platforms on hosted runners; nothing above changes that baseline.
