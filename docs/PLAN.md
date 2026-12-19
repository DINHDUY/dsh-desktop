# Sandbox desktop implementation plan

Implementation progress and executed evidence are tracked in [STATUS.md](STATUS.md). The remaining acceptance criteria below still apply; a partial native build does not complete this plan.

Build a Tauri desktop application that starts the Podman sandbox and displays its existing web interface. Each installer includes every runtime image required by its compose configuration as a platform-specific tar archive. The app reuses cached images, downloads compatible container releases from GitHub Container Registry, and applies them at a safe restart.

This is a proposed implementation, dated November 7, 2026. The confirmed targets are macOS, Windows, and Linux. Bundle or download Podman and automate setup where the OS permits, with app-managed containers. The GitHub organization, repository, signing identity, and public/private package visibility remain deployment inputs. Use `ghcr.io/<owner>/<image>` for containers; `<owner>.github.io` can host update metadata.

The inspected source is the sibling repository's `podman-compose.yml` (`../../deepseek-sandbox/podman-compose.yml`, outside this repository). It currently declares one service, `harness`, using `localhost/deepseek-harness:latest` with a local build. Container port 8080 maps to host port `${WEB_PORT:-8081}`. The desktop default will be `127.0.0.1:8080`, with an available loopback port selected if 8080 is occupied. The sibling `scripts/entrypoint.sh` launches `dsh web`; its per-start authentication token must be included when opening the UI.

Tool versions below were read from official package and release endpoints on November 7, 2026. They are proposed pins, not a tested compatibility matrix. Recheck them at implementation kickoff, retain exact lockfiles, and upgrade through CI rather than resolving `latest` during installation.

| Component        | Proposed version | Purpose                                          |
| ---------------- | ---------------- | ------------------------------------------------ |
| Tauri Rust crate | 2.12.5           | Native application and WebViews                  |
| Tauri CLI        | 2.12.4           | Development and installers                       |
| Rust stable      | 1.99.1           | Native controller; pin in `rust-toolchain.toml`  |
| Node.js LTS      | 26.13.0          | Frontend build tooling only                      |
| pnpm             | 12.18.0          | Frontend dependency lock and scripts             |
| TypeScript       | 7.0.2            | Small local startup/settings interface           |
| Vite             | 8.3.6            | Build bundled local assets                       |
| Podman           | 6.1.4            | Container runtime compatibility baseline         |
| podman-compose   | 1.6.0            | Explicit compose provider compatibility baseline |

Use the operating system's WebView: WKWebView on macOS, WebView2 on Windows, and WebKitGTK on Linux. The build-tool Node version is independent of the sandbox's existing Node 24 image. A small TypeScript interface is sufficient for setup, progress, recovery, and settings; the container supplies the main product UI.

```mermaid
flowchart LR
  Source[Adjacent sandbox compose] --> Build[Release build]
  Build --> Bundle[Tauri installer: compose, image manifest, tar archives]
  Bundle --> Native[Rust lifecycle controller]
  Feed[Signed release metadata on GitHub Pages] --> Native
  Registry[Images on ghcr.io] --> Cache[Podman layer cache and tar cache]
  Native --> Cache
  Native --> Compose[Pinned podman-compose provider]
  Compose --> Podman[Podman runtime]
  Podman --> UI[Container web UI on port 8080]
  UI --> View[Tauri product WebView via loopback]
```

1. **Establish the desktop project and compatibility checks.**

   Create the Tauri application here, with native modules for runtime discovery, compose preparation, image storage, updates, and application lifecycle. Keep the existing sandbox as the image and compose source. Resolve `../deepseek-sandbox/podman-compose.yml` relative to the project directory during development and release builds, using platform path APIs. Installed applications read the packaged copy from Tauri resources and require no sibling checkout.

   Verify the selected tool versions together on a small native build before fixing the release matrix. Commit Cargo and pnpm lockfiles, pin CI actions by revision, and document build prerequisites. Keep the supported container entrypoint as `dsh web`.

   Completion: each target OS can build and open the bundled startup interface; packaging fails clearly when the compose source is missing.

2. **Provision Podman and prepare an isolated compose project.**

   Detect the Podman executable and validate its supported version and connectivity. Reuse a compatible installation; otherwise provision a bundled runtime or download the official platform-specific distribution. Verify its signature or checksum against trusted release metadata before execution, cache verified downloads, and automate supported installation steps. Track which components the app owns. Preserve existing user installations and use official installers or OS package mechanisms where required.

   On macOS and Windows, create or select a dedicated app-owned Podman machine with sufficient memory, CPU, and disk for the compose limits. Detect virtualization and Windows WSL2 prerequisites, automate setup where permitted, surface required OS authorization or reboot steps, and resume afterward. Include the machine image and supporting binaries in provisioning. On Linux, use a supported rootless local Podman connection. Pass the chosen connection explicitly without changing the user's global default. Verify redistribution licenses and platform delivery before selecting which components to bundle.

   Select `podman-compose` explicitly. The inspected machine currently resolves `podman compose` to Docker Compose, so provider discovery alone is insufficient. Package a pinned standalone provider helper, including its Python runtime, or install that pinned helper into the app's private tool directory. Verify executable delivery and licensing on each supported OS before accepting this approach.

   Generate the runtime compose configuration from the source plus narrow desktop substitutions: remove build instructions, replace service image references with verified release images, disable implicit pulls, set the selected loopback port, and assign app-owned resource names. The source declares explicit network and volume names, so setting only the compose project name will not isolate it. Give the desktop its own persistent volume and network, and choose an available subnet. Preserve resource limits, read-only filesystems, capability drops, security options, and Podman-specific routes. Verify effective restrictions, including IPv6 behavior and provider-specific host gateways; reject unsupported isolation instead of silently starting with weaker settings.

   Completion: a machine without Podman can complete automated setup, including resumption after required OS steps. The desktop starts alongside the development stack without sharing its volume or network; the effective container and network configuration matches the sandbox restrictions.

3. **Package every runtime image and open the authenticated UI.**

   Resolve all services and supported compose profiles during release preparation. Enumerate and deduplicate every runtime image required by that configuration. Build the local harness image in CI, publish it to GHCR, and resolve each service to its immutable Linux platform manifest. Produce separate `linux/amd64` and `linux/arm64` archives, packaged into matching desktop installers. Builder-only stages do not need runtime archives.

   Export one OCI archive `.tar` per unique image using Podman. Package the archives, normalized compose file, and an image manifest through Tauri's resource bundler. The manifest records the release, compose checksum, service mapping, architecture, registry digest, image configuration digest, archive filename, byte count, and SHA-256. CI rejects missing service archives, inconsistent metadata, wrong architectures, and unintended runtime downloads.

   At startup, inspect the selected Podman image store. Import only absent images after verifying archive checksums and image identities. Assign app-owned release tags and verify their image IDs before use; do not rely on a registry digest reference surviving an archive export/import unchanged. Start compose with builds and pulls disabled.

   Wait for container health and an authenticated HTTP response through the host's actual published port. The existing healthcheck accepts responses below 500, including 401, so container health alone does not establish authenticated readiness. Obtain the token from the current container's current startup logs, validate it, and construct the loopback URL locally. Refresh it after every container restart. Redact tokens from app diagnostics and keep them out of persistent app settings.

   Load that URL into the product WebView. Keep its native command permissions empty, including custom Rust commands; grant setup commands only to a separate bundled local interface. Restrict navigation to the selected local origin and handle external links through a narrow native navigation policy. Never expose a Podman socket or an arbitrary shell command to web content.

   Completion: with Podman and its machine already provisioned, a clean image store starts from packaged tar files without registry access and displays the existing UI. Full offline first installation additionally requires redistribution of Podman, its machine image, and any missing OS WebView/runtime dependencies; that is separate from bundling the container images. Model calls and online tools retain their own network requirements.

4. **Add persistent caches and background container updates.**

   Keep settings, the active release, and recovery records in the OS application-data directory. Keep downloaded archives and temporary downloads in the OS cache directory, keyed by image digest and architecture. Use Podman's existing content-addressed layer store for image reuse. Keep user sessions in the dedicated named volume, outside cache cleanup. A missing cache must be recoverable from installed resources or GHCR.

   Start from cached images before checking the network. Check a signed channel manifest on startup and, initially, every six hours while the app is running, with jitter and configurable frequency. Use conditional HTTP requests and bounded retries. The signed manifest identifies a coherent compose-and-images release, per-platform digests, desktop compatibility, and update ordering. Embed its verification public key; reject invalid signatures, incompatible releases, and unauthorized downgrades. Publish metadata only after every referenced artifact is available.

   Automatically pull new images by digest from `ghcr.io`, reusing existing layers. Verify them, export verified tar archives for recovery, and record a release as ready only when every service image is present. Write downloads to temporary files and atomically finalize them; retain or resume work only after identity verification. Cache cleanup must respect active pulls, imports, containers, and updates. Retain the active and previous usable releases within a configurable disk budget, and report insufficient space before disturbing either.

   Default to public GHCR packages for unattended downloads. If private packages are required, add sign-in and store credentials through OS-backed secure storage; do not embed a personal access token in the app. A failed registry request must leave the running release available and show a retryable update status.

   Apply a ready release at the next app start or an explicit restart, never during an active session. Stop all volume writers and make a consistent backup before starting images that may migrate data. Switch the compose and image set as one recorded update, then verify authenticated readiness. On failure, restore the matching data backup before restarting the prior release. Image rollback alone is unsafe after a Session or database migration; follow the harness's [released-data compatibility requirements](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/session-format-status.md). Keep the failed data copy for recovery and never silently replace it with an empty volume.

   Completion: offline startup, cached restart, interrupted download, multi-service staging failure, insufficient disk, failed activation, and recovery all preserve the last usable release and user data.

5. **Finish lifecycle behavior and native distribution.**

   Enforce a single running app instance and serialize lifecycle operations. A second launch focuses the existing window. Track startup, readiness, stopping, recovery, and update state explicitly, with bounded timeouts and actionable failures. On container failure, return to the local recovery interface and reacquire authentication after restart.

   Default window close to stop the app-owned containers while preserving their volumes. Offer an explicit background mode if desired. Reconcile the source's `restart: unless-stopped` policy with that choice. Stop a machine only when ownership and absence of other workloads are established. Recover after an app crash without creating duplicate stacks. Never run global image or volume pruning.

   Build signed/notarized macOS installers, signed Windows installers, and selected Linux packages. Initial native targets are macOS arm64/x64, Windows x64, and Linux x64/arm64; Windows arm64 follows verified Podman and installer support. Measure actual image and installer sizes early, including format and hosting limits, because every installer carries the full required image set.

   Add signed native-app updates through Tauri's updater as a separate channel from container updates. Host updater metadata on GitHub Pages and binaries/signatures on GitHub Releases. Container-only releases can then ship without replacing the native app. Changes to the desktop/image compatibility protocol require a compatible native release first.

   Completion: a signed installed build can discover updates, shut down cleanly, recover from an interrupted launch, and retain user data through app upgrades and uninstall guidance.

6. **Validate release behavior on real target machines.**

   Test image-manifest validation, trusted update metadata, platform selection, cache retention, and lifecycle transitions in isolation. Use real Podman integration tests for archive import, effective network restrictions, compose-provider compatibility, authentication, port conflicts, concurrent launches, VM restarts, and data restoration. Isolate test ports, projects, networks, volumes, connections, and temporary directories; use observed readiness rather than fixed sleeps.

   Test installation on clean macOS, Windows, and Linux machines, covering both missing and existing Podman installations, interrupted runtime downloads, invalid runtime signatures, setup resumption after reboot, disconnected startup after provisioning, low disk space, lost network access during an update, and both container architectures. Verify WebView navigation and native-command denial from the container page. Check the real product UI, websocket reconnects, file interactions, and a real model flow with a dedicated test credential before release.

   Add the repository-required keyless recorded-session coverage for nontrivial user-visible behavior and record the real GUI flow for any implementation PR. During implementation, select focused checks with the repository's pre-push skill and complete the required artifact/consumer build checks for changed DSH code. Documentation and native Rust/frontend checks must cover the new desktop project explicitly.

   Completion: CI and native-machine evidence cover the supported matrix, and a release can be installed, launched offline after provisioning, updated, and recovered without losing sessions.

Implementation order is 1 → 2 → 3 for a usable offline-capable desktop build, then 4 for caching and automatic container downloads, followed by 5 and 6 for distribution. Establish tests alongside each phase. The first feasibility checks are compose restriction fidelity on all three hosts, authenticated WebView startup, standalone provider delivery, and installer size.

Official references: [Tauri capabilities](https://v2.tauri.app/security/capabilities/), [resource bundling](https://v2.tauri.app/develop/resources/), [signed updater](https://v2.tauri.app/plugin/updater/), [Podman compose providers](https://docs.podman.io/en/latest/markdown/podman-compose.1.html), [image archives](https://docs.podman.io/en/latest/markdown/podman-save.1.html), [Podman machines](https://docs.podman.io/en/latest/markdown/podman-machine-init.1.html), and [GitHub Container Registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry).

Version sources: [Tauri crate](https://crates.io/api/v1/crates/tauri), [Tauri CLI](https://registry.npmjs.org/@tauri-apps/cli/latest), [Rust stable](https://static.rust-lang.org/dist/channel-rust-stable.toml), [Node releases](https://nodejs.org/dist/index.json), [pnpm](https://registry.npmjs.org/pnpm/latest), [TypeScript](https://registry.npmjs.org/typescript/latest), [Vite](https://registry.npmjs.org/vite/latest), [Podman releases](https://github.com/containers/podman/releases/latest), and [podman-compose releases](https://github.com/containers/podman-compose/releases/latest).
