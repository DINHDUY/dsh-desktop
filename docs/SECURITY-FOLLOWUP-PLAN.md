# Security follow-up plan

This plan closes the findings from the [December 18, 2026 security review](SECURITY-REVIEW-2026-12-18.md) that [the remediation plan](SECURITY-REMEDIATION-PLAN.md) deliberately left open or only partially closed: the remaining SR-03 key-hygiene actions, the residual SR-04 metadata, and the whole of SR-05 repository governance. It also records what is already done so no step is repeated. Work the increments in order; each has its own completion gate.

## Current status (verified 2026-12-18)

| Finding                                     | State                        | Evidence                                                                                                                                                                                                           |
| ------------------------------------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| SR-01 dependency advisories                 | Closed                       | Pins updated, `Cargo.lock` regenerated, `pnpm audit` clean, `pnpm run audit` gate passes locally and in CI                                                                                                         |
| SR-02 hard-coded private-network exceptions | Closed                       | Removed; replaced by a settings-owned `NetworkPolicy` with the protected baseline; shipped 1.0.0 installer withdrawn from the release                                                                              |
| SR-06 Vite advisory                         | Closed                       | `vite ^8.4.4` (advisory patched at 8.3.7); loopback bind retained                                                                                                                                                  |
| SR-04 history rewrite                       | Closed for published history | History rewritten with `1316221+DINHDUY@users.noreply.github.com` identities and force-pushed; disclosed identifiers stay disclosed                                                                                |
| SR-03 key hygiene                           | Partial                      | Container-channel key rotated to a new Ed25519 root; `.credentials` and `keys/` are mode `0600`; unreachable key blobs purged (`git fsck` clean). Remaining: updater key, Apple app password, key storage location |
| SR-04 tree hygiene                          | Partial                      | Commit email still personal in this checkout's config; `memory.md`/`STATUS.md` still carry host-specific context                                                                                                   |
| SR-05 governance                            | Open                         | No `SECURITY.md`, `CODEOWNERS`, or Dependabot config; secret scanning, push protection and security updates disabled; `main` unprotected                                                                           |

## Increment 1 — finish local secret hygiene (SR-03 remainder)

1. Move the signing material out of the repository tree to a directory the checkout cannot ever reference casually, for example `~/.dsh-secrets/`, keeping mode `0600` files and `0700` directories. Update `TAURI_SIGNING_PRIVATE_KEY` and `DSH_CONTAINER_SIGNING_KEY_FILE` in `.credentials` to the new absolute locations and re-run one local build to prove the wiring.
2. Rotate the Apple app-specific password at appleid.apple.com, replace it in `.credentials`, and run one notarization submission so the old password is provably retired. Do not record the new value anywhere tracked.
3. Decide the updater-key trust root explicitly:
   - The 1.0.0 installer has been withdrawn and no client downloads are recorded, so reissuing under a fresh updater key is low-cost **for the next signed release**: generate a new minisign key, update `TAURI_SIGNING_PRIVATE_KEY` and `DSH_NATIVE_PUBLIC_KEY`, publish it inside the next installer, and retire the old public key from the channel only after the new release is live.
   - Until that release exists, the current key stays; rotating it earlier would break nothing published but also gains nothing.
   - Record the decision and its rationale in `.agents/memory.md`.
4. Completion gate: `keys/` no longer exists in the repo; a fresh `make build-installer` dry run (`resources:verify` plus `release:configure`) succeeds from the relocated paths; `.git/objects` contains no unreachable blobs (`git fsck --unreachable` empty after a build).

## Increment 2 — reduce tracked personal and host-specific metadata (SR-04 remainder)

1. Set the commit identity for this checkout to the GitHub no-reply address so future commits stop leaking the personal email: `git config user.name DINHDUY && git config user.email 1316221+DINHDUY@users.noreply.github.com`. Leave the global config untouched unless the user wants it changed globally.
2. Scrub the maintained tree of host-specific context that has no future-task value:
   - `.agents/memory.md`: replace the literal app-machine hash, workload names, and troubleshooting transcripts with portable facts (the pattern `dsh-desktop-{sha256(owner)[..18]}` and the one-VM-at-a-time constraint); keep sources and dates.
   - `docs/STATUS.md`: remove absolute local paths and the current-machine workload names; describe verifications by platform, not by host.
   - Keep team-id and public-key values only where they are needed to operate the release pipeline; they are public by nature but should not accumulate.
3. Add a pre-push guard so the scrub cannot regress silently: a tiny `scripts/check-metadata.mjs` that fails on personal email patterns and `/Users/<name>` absolute paths in tracked files (allowlist `docs/SECURITY-REVIEW-2026-12-18.md`, which quotes findings), wired into `pnpm docs:check`.
4. Completion gate: `pnpm docs:check` and the new guard pass on the maintained tree; a test commit authored with the no-reply identity verifies the config before reverting it.

## Increment 3 — public repository governance (SR-05)

1. Add `SECURITY.md` documenting private vulnerability reporting through GitHub's "Report a vulnerability" feature, the supported versions (1.0.1 and later), and the response expectation. Enable GitHub private vulnerability reporting via the API when enabling repository features.
2. Add `.github/dependabot.yml` covering the `cargo`, `npm`, and `github-actions` ecosystems on a weekly schedule with grouped minor/patch updates, so the audit gate's allowlist does not become stale.
3. Add `CODEOWNERS` mapping the whole repository to `@DINHDUY` so future protection rules and review requests have an owner.
4. Enable repository security settings via the API (all are currently disabled on public repos with no billing impact for these tiers): secret scanning, non-provider patterns where available, push protection, validity checks, and Dependabot security updates.
5. Protect `main`: require the `checks` workflow status, disallow force pushes and deletions, and require pull requests (self-review acceptable for a solo repository) — the release workflow keeps working because publication runs from `workflow_dispatch`/tags, not pushes to `main`.
6. Keep the advisory gate authoritative: `pnpm run audit` (vulnerabilities always fail; policy entries fail when stale) stays wired in CI exactly as implemented.
7. Completion gate: a probe push to `main` without a pull request is rejected; a secret-shaped test string is blocked by push protection; Dependabot opens its first (harmless) pull request; the security tab shows private reporting enabled.

## Increment 4 — cross-platform acceptance (review item 6, separate release-support effort)

Track, but do not bundle with the governance work: clean-machine installation and restart-required network-policy acceptance on Windows x64/x86 and Linux, plus adversarial network testing. This is the path to describing the release as generally supported rather than macOS-arm64-evidenced. It needs separate runners and credentials; record progress in `docs/STATUS.md`, not in memory.

## Execution record (2026-12-20)

Increments 1–3 were implemented and pushed; see the follow-up status section of [STATUS.md](STATUS.md) for the executed checks and the remote-governance state, including the manual items that remain (Apple app-password rotation, updater-key reissue at the next signed release, private vulnerability-reporting confirmation, and the validity-check/non-provider-pattern toggles).

## Final gate

Run `pnpm check`, `pnpm test:podman`, `pnpm test:native`, and `pnpm run audit` after increments 1–3 and refresh `docs/STATUS.md` with executed evidence per platform. Never convert a skipped or platform-missing check into a passing result. Already-disclosed identifiers, notarization ids, and the old updater public key remain treated as disclosed; no further history rewrite is planned unless a new leak is found.
