# DSH Desktop

A Tauri application that starts an app-owned Podman sandbox and opens its existing authenticated web interface. The native controller owns runtime setup, resource isolation, image archives and recovery. The container WebView has no native commands; the bundled startup interface owns setup controls.

See the [deployment architecture](.github/modernize/assessment/engines/facts/architecture-diagram.md) for the guard and harness containers, network boundaries, and sandbox lifecycle.

The icon reuses the existing DeepSeek Harness artwork. Its [MIT notice](resources/notices/DeepSeek-MIT.txt) is included in application resources; standalone runtime helpers carry their own sources and notices.

This repository is independent of the parent Harness checkout. Use this directory's scripts and lockfiles. Development/release preparation reads the sibling sandbox compose (`../deepseek-sandbox/podman-compose.yml`, outside this repository); installed applications use packaged resources. The [implementation plan](docs/PLAN.md) remains the acceptance criteria.

## Why sandboxed with Podman instead of running Harness on the desktop directly

DeepSeek Harness is an agent: a language model chooses which commands to run, and running it directly on your Mac means those commands inherit your full user permissions. A wrong `rm`, a bad edit, or instructions hidden in a web page the agent reads (prompt injection) would reach your home directory, SSH keys, cloud credentials and every loopback service on your network. The same argument applies to the harness's fast-moving dependency tree: the supply-chain surface of a native install is everything npm installs for you.

DSH Desktop keeps the Harness experience — the same authenticated web interface — but executes it inside a disposable, hardened container so a mistake stays inside the box. Podman is the runtime that makes this practical without a privileged daemon: containers run rootless from end to end (non-root `dshuser` in the image, a dedicated rootless machine for the app), the application owns and labels every machine, network and volume it creates, and startup refuses weakened isolation (for example enabled IPv6 or missing blackhole routes). The container's WebView deliberately has no Podman socket, no native commands and no shell access, enforced by an automated smoke test.

Private networking follows the same hardened-by-default rule. The sandbox network blackholes protected private and carrier-grade ranges in its rendered routing, and startup verifies those effective routes before it opens the interface. The **Network isolation** setup section lets you add further blocked CIDRs or explicitly allow single private hosts (`/32`); the protected baseline can never be removed, and exceptions apply only at an explicit restart. One consequence to weigh: every process and agent command inside the sandbox can contact an allowed host, so routers, storage administration and credential services should stay off the allowlist.

A native install also leaves lifecycle and cleanup as manual hygiene: no single owner for images, volumes or background processes. Here the desktop owns its resources explicitly — labelled for removal, sessions preserved in a named volume, and uninstall never touching anything belonging to another installation or workload.

## Build and checks

Use Rust 1.99.1, Node 26.13.0 and pnpm 12.18.0. Install pnpm with `npm install --global pnpm@12.18.0`, then `pnpm install --frozen-lockfile`. Rust's pinned toolchain installs through rustup. macOS requires Xcode command-line tools; Windows requires MSVC C++ build tools and WebView2; Linux requires WebKitGTK 4.1, appindicator, librsvg and patchelf development packages. The [CI matrix](.github/workflows/checks.yml) uses the same commands.

The [Makefile](Makefile) provides shortcuts for every package script. Run `make` or `make help` to list targets, `make install` for a frozen-lockfile install, and `make check` for the shared checks. Use hyphens for script separators, such as `make test-native`. Override the pnpm executable with `PNPM=/path/to/pnpm` and pass extra arguments with `ARGS`, for example `make release-native ARGS=collect`.

See [configuration](docs/CONFIGURATION.md) for `.env` examples, runtime delivery, signing keys and GitHub variables/secrets.

| Command                  | Evidence                                                                                          |
| ------------------------ | ------------------------------------------------------------------------------------------------- |
| `pnpm format:check`      | Frontend/configuration and Rust formatting                                                        |
| `pnpm lint`              | Biome and all-workspace Clippy with warnings rejected                                             |
| `pnpm typecheck`         | Strict TypeScript and both Rust workspace packages                                                |
| `pnpm test`              | Deterministic frontend and native controller tests                                                |
| `pnpm build`             | Frontend production assets and native debug application                                           |
| `pnpm check`             | The five checks above, noninteractive                                                             |
| `pnpm test:ui`           | Browser startup-interface behavior; install Chromium with `pnpm exec playwright install chromium` |
| `pnpm test:podman`       | Real isolated archive import, authentication, restart and volume recovery                         |
| `pnpm test:native`       | Real Tauri container WebView and native permission-denial smoke                                   |
| `pnpm runtime:prepare`   | Standalone compose helper, bundled Python, checksum-locked sources and notices                    |
| `pnpm runtime:configure` | Apply trusted runtime delivery from `.env` for development                                        |
| `pnpm docs:check`        | Local documentation links and whitespace                                                          |

For a development image bundle with a provisioned Podman connection and the sibling harness image already built, run `DSH_DEVELOPMENT=1 DSH_IMAGE_PLATFORM=linux/arm64 pnpm resources:prepare` (use `linux/amd64` on x64). Set `DSH_PODMAN_CONNECTION` explicitly for build-time image operations. Configure trusted runtime delivery with `DSH_RUNTIME_MANIFEST_FILE` and `pnpm runtime:configure`; the desktop creates its own machine instead of selecting the build connection. Start development with `pnpm dev`. Release preparation requires immutable GHCR references; `pnpm build:installer` runs archive and release-input gates before Tauri packaging. With `DSH_DEVELOPMENT=1` and locally prepared development images, `make build-installer` instead writes a development Tauri configuration and skips the signed-release and update-channel gates; such installers are unsigned by default and not publication-ready. [Configuration](docs/CONFIGURATION.md) describes configuration and signing.

## Runtime and data

The desktop selects Podman 6.1.x and podman-compose 1.6.0 explicitly. It verifies and installs a matching packaged helper without network access, or selects the configured verified tools distribution. macOS/Windows use a dedicated rootless machine; Linux requires rootless Podman. Compose substitutes only desktop images, loopback binding and resource ownership while preserving source restrictions. It omits the source restart policy so stopped containers are not automatically restarted. Startup rejects unsupported effective restrictions, including enabled IPv6 and missing blackhole routes.

Settings, lifecycle journals and session backups live in the OS application-data directory. Recovery image tars live in the OS cache directory. Sessions live in the desktop's labelled named volume, never in the cache. No global image or volume pruning occurs. Closing a window while the sandbox is ready hides it to the system tray; choosing Quit stops the owned containers. The app leaves machines running to preserve other workloads. A second launch focuses the existing window.

Container updates validate an embedded Ed25519 public key, both coherent architectures, desktop compatibility and monotonic sequence. They stage all images before recording readiness and activate only on startup or explicit restart. Verified local images can stage recovery archives without registry access. Shared image identities count once against retention budgets. Activation stops volume writers and exports a consistent backup. Recovery retains a failed-data copy and restores data before launching the old image set. Failed recovery and missing persistent volumes remain visible; the app refuses empty replacements. Native updates verify downloaded artifacts before stopping the sandbox.

Uninstalling the app does not authorize removing Podman, machines or session volumes. Back up/export sessions first, then identify this installation's owner in application settings before removing any labelled resources. Preserve recovery backups until the restored sessions have been inspected. Private GHCR authentication is not configured; production container packages currently require public access.
