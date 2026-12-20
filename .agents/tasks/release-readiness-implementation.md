# Release readiness implementation

## Objective

Implement the repo-side items of docs/RELEASE-READINESS-PLAN.md: immutable release descriptor, version coherence, staged release workflow, reusable acceptance, single Pages writer, candidate records, publication verification, and rehearsal mode.

## Status

Implementation complete on `master` (uncommitted working tree; base `2623815`). Publication itself remains blocked on GitHub infrastructure (environments, acceptance machines, signing inputs), and Section 1 (sibling sandbox source publication) needs separate authorization.

## Changed

- New: `scripts/release-descriptor.mjs` (prepare/verify/runtime/compose-check), `scripts/version-check.mjs` (wired into `pnpm check`), `scripts/pages-site.mjs` + `scripts/pages-landing.html`, `scripts/accept-candidate.mjs`, workflows `runner-feasibility.yml`, tests `release-readiness.test.mjs`, `version-check.test.mjs`.
- Rewritten: `release.yml` (prepare -> images -> hosted signed candidates -> workflow_call acceptance -> protected `release-production` publish -> reusable pages -> post-deployment compare; `publish` input drives rehearsal), `native-acceptance.yml` (reusable with descriptor/candidate inputs, manual diagnostic entry kept), `pages.yml` (workflow_call only; committed `native-channel.json` deleted).
- Extended: `native-release.mjs` (candidate records with descriptor/commit binding, `records` op), `publish-native.mjs` (record-identity gate; only recorded files publish), `resources.mjs`/`.env.example`/`docs/CONFIGURATION.md` (`DSH_RELEASE_VERSION` renamed to `DSH_CONTAINER_VERSION`).

## Checks executed (macOS arm64, 2026-12-20)

- vitest: 32 passed (6 files, incl. new descriptor/record/Pages tests).
- `pnpm format:check`, `biome lint --error-on-warnings`, `tsc --noEmit`, `node scripts/version-check.mjs`, `pnpm docs:check`, `pnpm audit`: passed.
- All six workflow YAMLs parse. Not run here (no Rust/frontend change): cargo clippy/tests, installer builds, workflow dispatches, real Podman acceptance, signing.

## Decisions

- Acceptance exercises the exact-commit source build for app-level smoke (native-smoke is debug-only; `compile_error!` forbids it in release installs). Candidate steps verify released-artifact identity, signatures and unpacked payload instead; installer launch checks remain follow-up work on provisioned machines.
- Hosted runner labels are defaults overridable by `DSH_*_RUNNER` variables; Linux hosted use requires `runner-feasibility.yml` evidence.

## Sandbox source (resolved 2026-12-20, user-authorized)

Sibling repo fast-forwarded to `84ff5e8` (no overlap with local edits); the guard-topology `podman-compose.yml` committed alone as `9b78d648597dbe24525258454f26c598f15ca349` and pushed to `origin/master` (deepseek-harness-sandbox; GitHub notes a move to DINHDUY/dsh-sandbox). Clean clone of that SHA verifies compose `e42736…`, guard/harness topology and hardening, and passes `compose-routes-check.sh`. Unrelated dirty edits (Makefile ALLOWED_HOSTS, ci.yml branch list, LICENSE, AGENTS.md/docs/prompts/.agents) left uncommitted. Set `DSH_SANDBOX_REVISION` to that SHA and `DSH_SANDBOX_REPOSITORY` to `DINHDUY/deepseek-harness-sandbox`.

## Next

Remaining GitHub Actions preparation is documented step by step (environments, variables, keys, runtime manifests, Apple/Windows signing, runner feasibility, acceptance machines, rehearsal, publication) in [docs/GITHUB-ACTIONS-SETUP.md](../../docs/GITHUB-ACTIONS-SETUP.md); run those phases, then dispatch a non-publishing rehearsal before any `publish: true` (requires user authorization). Desktop-repo changes from this task are still uncommitted on `master` (base `2623815`).
