# Network isolation remediation

## Objective and acceptance

Implement and verify network isolation across guard topology, endpoint policy, firewall compilation and verification, resource packaging, Settings UI, legacy-settings migration, and real runtime behavior.

## Status

Implementation complete; release publication is blocked by unavailable GitHub release infrastructure. Worktree is on `master`, tracking `origin/main`; base revision was `458da64`.

## Completed

- Added the guard service and generated firewall policy, endpoint exceptions, route reconciliation, secure migration, and Settings UI.
- Added unit, migration, runtime, native-smoke, and Playwright coverage; updated resource preparation and release scripts.
- Corrected guard teardown ordering and development release-manifest adoption.

## Verification (macOS arm64, 2026-12-20)

- `pnpm check` — passed (format, lint, typecheck, unit tests, UI/native builds).
- `pnpm docs:check` and `pnpm audit` — passed.
- `DSH_TEST_CONNECTION=dsh-desktop-8ab55250a317b10f50 DSH_TEST_PROVIDER=/opt/homebrew/bin/podman-compose pnpm test:podman` — passed, real Podman (356s).
- Same isolated connection/provider with `pnpm test:native` — passed; real Tauri WebView, native command/navigation denial, and owned-resource shutdown verified.
- Playwright setup suite — 5 passed against the already-running workspace Vite server; temporary config was removed.
- Plain `pnpm test:ui` could not start because port 1420 was occupied by this workspace's Vite server.

## Release blocker and next action

GitHub currently exposes only the `github-pages` environment and no available self-hosted runners. The signed-release workflow requires five platform runners, their named environments, release variables, and signing inputs. Restore/provision those prerequisites, then bump the release version and dispatch the signed-release workflow with publication enabled.
