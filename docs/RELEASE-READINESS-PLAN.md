# Release readiness plan

This plan separates reproducible release builds from real native acceptance, provisions the inputs required for signed distribution, publishes the tested sandbox topology, makes GitHub Pages a single coordinated publication, and enforces one native version across all manifests. It refines the native distribution and real-machine acceptance work in [PLAN.md](PLAN.md).

The required release order is:

```text
publish sandbox source -> prepare immutable release descriptor -> build signed candidates
-> accept exact candidates on real platforms -> verify artifacts and channels
-> approve publication -> publish assets -> deploy the complete Pages site once
```

## Current evidence

The following observations were verified on December 20, 2026:

- [release.yml](../.github/workflows/release.yml) runs `pnpm test:podman` and `pnpm test:native` in each native packaging job before `pnpm build:installer`. Every job targets a repository self-hosted runner label.
- [native-acceptance.yml](../.github/workflows/native-acceptance.yml) duplicates the real Podman and Tauri acceptance on the same self-hosted labels but is not connected to release publication.
- The GitHub repository has no repository Actions variables, repository secrets, or registered repository runners. Its only environment is `github-pages`.
- [checks.yml](../.github/workflows/checks.yml) already passes ordinary checks on hosted macOS ARM64, macOS Intel, Windows x64, Linux x64, and Linux ARM64 runners. This establishes a compilation and unit/browser-test baseline, not Podman or installed-application acceptance.
- The sibling sandbox working tree changes `podman-compose.yml` from a single harness service to a guard-owned network namespace. Resolved on December 20, 2026 under explicit user authorization: the guard-topology change was committed as `9b78d648597dbe24525258454f26c598f15ca349` and pushed to `origin/master`; a clean clone of that exact SHA reproduces the tested compose SHA-256 `e42736133a0c9076fc55ec14a9084710384483f22cf4ec69533edd64c1bc40a0` with the guard service, guard-owned loopback publication, harness `network_mode: service:guard`, and the unchanged hardening. Unrelated local edits (Makefile allow-host, CI branch list, LICENSE, agent files) were deliberately left uncommitted.
- Both [release.yml](../.github/workflows/release.yml) and [pages.yml](../.github/workflows/pages.yml) can deploy GitHub Pages. The latter publishes the committed `native-channel.json`, so it can replace newer generated channels. (Resolved: Pages is now reusable-only and the committed fixture was removed.)
- The native version is currently repeated in [package.json](../package.json), [Cargo.toml](../Cargo.toml), and [tauri.conf.json](../src-tauri/tauri.conf.json). The container release identifier is a separate value whose current validation does not accept dotted SemVer.

## Acceptance criteria

1. Packaging jobs do not start Podman or a Podman machine and can build all five signed candidates on suitable hosted build runners.
2. Release publication is impossible unless real Podman and actual Tauri/WebView acceptance succeeds for every supported target against the exact candidate artifacts and immutable release descriptor.
3. A clean checkout of the pinned, remotely available sandbox commit reproduces the compose topology and checksum used to build and test the release.
4. Every required public input and secret has an explicit owner, scope, format check, rotation procedure, and protected GitHub environment where appropriate.
5. Exactly one job can call `actions/deploy-pages`, and its single site artifact contains the index plus the newly verified native and container channels.
6. One preflight check proves that the package, Cargo workspace, and Tauri versions match before any image build, signing operation, or publication.
7. Native updater signatures, OS code signatures, notarization, immutable image identities, release URLs, and both signed channels are verified before Pages makes the release discoverable to installed clients.
8. A non-publishing rehearsal exercises preparation, build, signing, acceptance, and verification without changing the live update feeds.

## 1. Publish the tested sandbox source

Treat the sandbox source as the first release prerequisite, not as a workflow variable to fill later.

1. Review the sibling repository's dirty files and isolate the complete guard-topology change. Include only required compose, parity, test, and documentation changes; do not sweep unrelated local edits into the source commit.
2. Verify that every sandbox run path retains its hardening controls and run the sibling repository's required static and real-Podman checks, including its network-policy parity check.
3. Commit and push the coherent source change to its intended remote branch under separate authorization. Record the resulting 40-character commit SHA.
4. Clone that exact SHA into a clean temporary checkout and verify its compose checksum and effective service topology. The clean checkout must contain the guard service, guard-owned loopback publication, harness `network_mode: service:guard`, and the expected hardening.
5. Set the release descriptor's sandbox repository and revision only after the clean-checkout verification passes. Both release build and native acceptance must consume that same descriptor rather than rereading mutable repository variables independently.

The release must fail before building images if the SHA is absent from the configured remote, the checked-out commit differs, or the compose checksum does not match the descriptor.

## 2. Create one immutable release descriptor

Add a credential-free preparation job at the start of [release.yml](../.github/workflows/release.yml). It should validate public inputs once and upload a small descriptor artifact consumed by every downstream job.

The descriptor records:

- desktop Git commit and native SemVer;
- container release identifier and strictly increasing sequence;
- sandbox repository, commit, and compose SHA-256;
- GHCR owner and image names;
- native and container update URLs and public verification keys;
- all five runtime manifests and their checksums;
- expected native targets and Linux image architectures;
- workflow run ID and a schema version.

The descriptor must contain no credential, private key, bearer URL, or test launch token. Give the serialized descriptor its own SHA-256 and include that identity in candidate metadata and acceptance evidence. Downstream jobs fail if an input conflicts with it.

Prefer reviewed files for the five public runtime manifests so URL and checksum changes receive a source diff. If Actions variables continue to carry the JSON, the preparation job must normalize and checksum them into the immutable descriptor before any matrix starts.

## 3. Split candidate builds from real native acceptance

Refactor [release.yml](../.github/workflows/release.yml) into the following stages.

### Prepare

Validate version coherence, the source revision, runtime manifests, public keys, destination URLs, required secret names, and target completeness. Do not expose secret values in errors or diagnostics.

### Build runtime images

Build the harness and guard images for `linux/amd64` and `linux/arm64`, push immutable platform manifests to a staging location, and package verified OCI archives. Staged digests must not become client-discoverable through either live channel.

First run a feasibility workflow on `ubuntu-24.04` and `ubuntu-24.04-arm` that installs the pinned Podman toolchain and executes the real image build, export, import, and rootless networking checks. Use those hosted runners only after this evidence passes; otherwise route the image jobs to managed native Linux VMs.

### Build signed native candidates

Use hosted native build runners unless a signing provider imposes a stricter machine requirement:

| Target           | Proposed build runner | Build responsibility                                    |
| ---------------- | --------------------- | ------------------------------------------------------- |
| `darwin-aarch64` | `macos-15`            | ARM64 app, DMG, updater artifact, signing, notarization |
| `darwin-x86_64`  | `macos-15-intel`      | Intel app, DMG, updater artifact, signing, notarization |
| `windows-x86_64` | `windows-2025`        | NSIS/updater artifacts and Authenticode signing         |
| `linux-x86_64`   | `ubuntu-24.04`        | AppImage and updater artifact                           |
| `linux-aarch64`  | `ubuntu-24.04-arm`    | ARM64 AppImage and updater artifact                     |

Candidate jobs may run deterministic format, lint, type, unit, and build checks. Remove `pnpm test:podman` and `pnpm test:native` from these jobs. Packaging must consume the matching image archive and descriptor without requiring a Podman executable or VM.

Upload each candidate with a record containing the descriptor checksum, desktop commit, target, application version, filename, byte count, SHA-256, updater signature, and relevant OS-signing evidence.

### Accept exact candidates

Make [native-acceptance.yml](../.github/workflows/native-acceptance.yml) a reusable `workflow_call` workflow while retaining a manual diagnostic entrypoint. The release workflow calls it with the candidate artifact names and descriptor identity. It must not search for an earlier successful workflow run or accept evidence for another commit.

Use the following acceptance machines:

- macOS ARM64 and Intel: dedicated physical Macs or managed bare-metal Macs that expose Apple's virtualization facilities to Podman. GitHub-hosted ARM64 runners are excluded because GitHub documents that nested virtualization is unsupported by Apple's Virtualization Framework.
- Windows x64: a dedicated host or a managed/Azure VM size on which WSL2 or Hyper-V nested virtualization and a Podman machine have been proven. Record that feasibility result before registering the runner for release use.
- Linux x64 and ARM64: provisionally use GitHub-hosted native runners. Validate rootless Podman plus the actual Tauri application under Xvfb or an equivalent headless display first. If kernel, user-namespace, WebKitGTK, or display behavior is insufficient, use managed native Linux VMs.

Real acceptance continues to run `pnpm test:podman` and the existing actual-Tauri `pnpm test:native`; browser-only Playwright coverage cannot replace either. Extend the harness as needed to install or unpack the candidate and run its released binary and packaged resources instead of silently rebuilding a debug binary from source. Installer changes also require installation and launch checks for the DMG/app, NSIS installer, and AppImage on their native platforms.

Acceptance evidence identifies the descriptor checksum, candidate SHA-256, OS and architecture, runner image or host identity, Podman and compose-provider versions, and outcomes. It must redact startup tokens and credentials and demonstrate cleanup of test-owned containers, networks, volumes, connections, and temporary installations.

### Gate publication

The verification and publication jobs must depend on every candidate build and acceptance matrix result. A skipped, cancelled, missing, stale, or partially successful matrix is a release failure. Put the state-changing publication job behind a protected `release-production` environment and restrict it to the intended default branch or release tags.

## 4. Provision public inputs and signing credentials

Create a protected `release-signing` environment for build-time signing material and a separately approved `release-production` environment for publication. Keep public, stable configuration in reviewed files or repository variables; keep credentials in environment secrets. Avoid dynamic per-runner environment names that would require duplicating the same private key across five environments.

### Public configuration

| Input                                                 | Expected scope                                                                  |
| ----------------------------------------------------- | ------------------------------------------------------------------------------- |
| GitHub owner, repository, image names                 | Repository variable or reviewed configuration                                   |
| Sandbox repository, commit, compose checksum          | Release descriptor input pinned before dispatch                                 |
| Container identifier and sequence                     | Release descriptor input                                                        |
| Native and container update URLs                      | Repository variable                                                             |
| Native and container public keys                      | Reviewed configuration and repository variable if the workflow needs it         |
| Five runtime delivery manifests                       | Prefer reviewed files; otherwise repository variables normalized by preparation |
| Windows signing command and public signer identifiers | Reviewed configuration or repository variable                                   |
| Test executable, provider, and connection names       | Acceptance-environment variables scoped to each real machine                    |

### Secrets

| Secret                               | Use                                                                    |
| ------------------------------------ | ---------------------------------------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | Sign native updater artifacts                                          |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Unlock the Tauri updater key                                           |
| `DSH_CONTAINER_SIGNING_KEY`          | Sign coherent container-channel metadata                               |
| `APPLE_CERTIFICATE`                  | Base64-encoded Developer ID `.p12` for hosted macOS builds             |
| `APPLE_CERTIFICATE_PASSWORD`         | Import the Developer ID certificate                                    |
| `KEYCHAIN_PASSWORD`                  | Protect the temporary macOS build keychain                             |
| `APPLE_ID` and `APPLE_PASSWORD`      | Submit for notarization; use an app-specific password                  |
| Windows signing credential           | Access the selected code-signing key without committing or printing it |

Store the Apple team ID and signing identity as non-secret configuration when appropriate. On hosted macOS, decode the certificate into the runner temporary directory, create and unlock a temporary keychain, import the certificate for `codesign`, set the key partition list, derive or validate the signing identity, and delete the certificate and keychain in an unconditional cleanup step. Follow the [Tauri macOS signing guide](https://v2.tauri.app/distribute/sign/macos/).

Prefer an HSM or Azure Key Vault-backed Windows certificate with GitHub OIDC when the signing service supports it, using Tauri's custom sign command. If a PFX is unavoidable, import it into a temporary current-user certificate store, protect it with environment secrets, and remove it unconditionally. Verify the chosen approach against the [Tauri Windows signing guide](https://v2.tauri.app/distribute/sign/windows/).

Document credential owners, expiry dates, renewal steps, and a key-rotation rehearsal outside the keys themselves. Key rotation must publish compatible verification keys before artifacts signed only by the new key become discoverable.

## 5. Make Pages a single coordinated publication

Remove the independent push and manual deployment path in [pages.yml](../.github/workflows/pages.yml), or convert it into a reusable job callable only by the release workflow. There must be one `actions/deploy-pages` call across `.github/workflows`.

After all candidates and channels pass verification, assemble one site directory containing:

- the static index;
- the newly generated `native-channel.json` with all five native targets;
- the newly generated `container-channel.json` covering both Linux image architectures.

Upload that directory once with `actions/upload-pages-artifact` and deploy it once under the existing protected `github-pages` environment and one shared `pages` concurrency group. The committed `native-channel.json` must no longer be a publication source; it was removed from the repository root in this implementation.

Publish GitHub Release assets before Pages, then download each public URL and reverify bytes and signatures. If asset publication or verification fails, do not deploy Pages, so installed clients continue to see the previous coherent channels. Design reruns to reuse or safely reconcile the same version rather than creating conflicting release tags.

## 6. Bump versions through one checked operation

Choose the next native SemVer as an explicit release input. Update these files together:

- [package.json](../package.json);
- the workspace package version in [Cargo.toml](../Cargo.toml);
- [tauri.conf.json](../src-tauri/tauri.conf.json);
- workspace package entries in `Cargo.lock` generated by Cargo.

Add a non-mutating version-coherence check to the normal repository checks and the release preparation job. It must parse the three owning manifests, require exact equality, verify lockfile workspace entries, and compare the result with the requested release version.

Keep the container release identifier semantically separate from native SemVer, as described in [CONFIGURATION.md](CONFIGURATION.md). Rename the input to make that distinction explicit or derive its filesystem-safe form from a separately declared container release version. Do not allow a generic `DSH_RELEASE_VERSION` to appear to match native SemVer while accepting a different syntax and meaning.

Generated native channel metadata must take its version only from the validated native version. Container compatibility ranges must be derived from that same value and verified in both architecture manifests.

## 7. Verify before publishing

Run platform-local OS verification before candidate artifacts leave their build or acceptance machine:

- macOS: strict deep `codesign` verification, Gatekeeper assessment, notarization result, and staple validation for the distributed application and DMG;
- Windows: Authenticode verification of every distributed executable/installer, including certificate chain, expected subject, digest algorithm, and trusted timestamp;
- Linux: AppImage launch on the target architecture plus updater signature verification.

Run platform-independent aggregation checks before publication:

- exactly one updater artifact and valid version-bound Tauri signature for every target;
- candidate byte count and SHA-256 match their build records and acceptance evidence;
- every native channel URL targets the selected repository, tag, version, and verified filename;
- both immutable GHCR platform manifests and configuration blobs exist, match their signed digests, and declare the expected architecture;
- both container releases share one sequence, compose checksum, desktop compatibility range, and service mapping;
- the container envelope verifies against the embedded public key;
- neither channel contains a missing platform, mutable image reference, credential, local path, or staging URL.

After publication, download every native asset and both live channel files through their public HTTPS URLs and repeat signature and identity verification. Compare the live Pages files byte-for-byte with the verified site artifact.

## 8. Rehearse and release

1. Add a non-publishing dispatch mode that still prepares, builds, signs, accepts, and verifies the complete candidate set. It may stage immutable image digests but must not create the public GitHub Release or deploy Pages.
2. Run the Linux hosted-runner feasibility jobs and record separately whether x64 and ARM64 Podman and real headless Tauri acceptance pass.
3. Register and validate each macOS and Windows acceptance machine with a harmless diagnostic workflow before granting it release credentials.
4. Run a full non-publishing rehearsal for the intended desktop commit, sandbox commit, versions, runtime manifests, and signing keys.
5. Review the descriptor, all five candidate records, real-platform evidence, OS signing evidence, and generated channels.
6. Approve the protected publication environment. Publish assets, verify their public URLs, then deploy the complete Pages artifact once.
7. Perform post-publication verification from an uncredentialed client and retain the workflow run, descriptor, artifact checksums, and acceptance evidence as the release record.

## Required checks for implementation

Workflow and script changes require focused behavior tests for missing inputs, version mismatch, stale descriptor/candidate evidence, incomplete matrices, invalid signatures, publication failure, and prevention of a Pages rollback. Run the repository's formatting, linting, type, unit, build, documentation, and audit entrypoints after the latest relevant edit.

Platform-specific evidence must come from the affected platform. Hosted compilation, browser tests, mocks, or another operating system cannot substitute for Podman, native WebView, installer, code-signing, notarization, or cleanup verification.

Implementation is complete only when a final rehearsal satisfies every acceptance criterion, the live publication path has one Pages writer, all temporary credentials and test resources are cleaned up, and the release can remain on the previous channels after any pre-deployment failure.

## References

- [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), including the macOS ARM64 nested-virtualization limitation
- [GitHub Pages custom workflows](https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages)
- [Tauri macOS code signing](https://v2.tauri.app/distribute/sign/macos/)
- [Tauri Windows code signing](https://v2.tauri.app/distribute/sign/windows/)
- [Tauri updater signing](https://v2.tauri.app/plugin/updater/)
