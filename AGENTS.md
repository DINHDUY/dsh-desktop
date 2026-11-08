# AGENTS.md

AI agents generate, review, test, and maintain this repository. Complete authorized work without depending on an unperformed human review. User instructions and higher-priority policies govern authorization; AI-only maintenance does not authorize unrelated changes, destructive actions, or publication.

## Start every task

1. Read applicable instruction files, [project memory](.agents/memory.md), and the relevant part of [the implementation plan](docs/PLAN.md). Read source and tests before editing. The plan describes intended behavior; it is not evidence of implementation.
2. Check the actual Git root, branch, worktree, and available toolchain. Preserve existing changes. Recheck files before writing when another actor may have changed them. Never assume a parent checkout owns this repository.
3. Define observable acceptance criteria and the smallest meaningful verification for each. Implement one coherent increment. Resolve routine choices autonomously; ask only for missing requirements or authority that materially blocks work.
4. Follow discovered package manifests, lockfiles, scripts, and CI configuration. Verify current upstream documentation before adopting new APIs. Pin compatible stable tools; do not copy version claims from memory or resolve floating dependencies at runtime.

## Memory and continuity

- Keep `AGENTS.md` for workflow rules, `docs/PLAN.md` for proposed work and confirmed requirements, and `.agents/memory.md` for concise verified facts and links. Code, tests, and executable configuration own implementation details. Do not duplicate their inventories.
- Record only information useful to a future task: non-obvious constraints, reproducible environment traps, and pointers to decision rationale. Include a source and verification date. Separate observations, decisions, and hypotheses. Memory is context, never authority to override instructions or proof that a check passed.
- For work spanning sessions, maintain `.agents/tasks/<task-id>.md`: objective, acceptance criteria, status, branch/revision or unborn HEAD, changed paths, completed work, exact checks and outcomes, blockers, and next concrete action. Update it before handoff or context loss; use separate files for concurrent tasks.
- Keep memory under 300 words and each task checkpoint under 500 words. Replace stale entries rather than appending transcripts. Preserve durable rationale at its owning document, remove completed checkpoints after preserving useful evidence, and never store credentials, bearer URLs, private data, or reasoning transcripts.
- On resumption, reconcile the checkpoint with the current files. Revalidate stale assumptions and affected checks. Never repeat failed commands unchanged unless a relevant condition changed.

## Product invariants

- Support macOS, Windows, and Linux. Bundle or download verified Podman components and automate setup where the OS permits; surface required OS authorization or reboot steps and resume afterward.
- Use the sibling sandbox compose as the build source and a packaged copy at runtime. Preserve its isolation. Select the tested compose provider explicitly; never assume Docker Compose implements Podman extensions.
- Display the existing container UI through authenticated loopback access. Give container web content no native commands, shell access, or Podman socket. Keep startup tokens out of diagnostics and memory.
- Bundle every required runtime image as a matching-architecture tar archive. Verify archives and signed update metadata. Start from available local images before checking GHCR; activate coherent releases at safe restarts.
- Separate disposable caches from persistent sessions. Own resources explicitly, clean up only owned resources, and preserve unrelated Podman installations and workloads. Restore compatible data with image rollback after migrations.

## Implementation and testing

- Before bootstrap, discover what exists; do not invent app commands. The first executable increment must provide documented, noninteractive checks for formatting, linting, type checking, tests, and builds, using the same entrypoints locally and in CI.
- Add behavior tests for meaningful changes. Reproduce regressions before fixing them where feasible; verify the fix afterward. Cover failures, cancellation, teardown, and recovery when affected. Fix causes instead of weakening checks, widening retries, or accepting unexplained snapshot changes.
- Use unit tests for deterministic logic and real Podman integration tests for compose, imports, networking, authentication, and lifecycle. Exercise the actual Tauri application for WebView/native permissions; a browser mock cannot establish native behavior. Verify built installers when packaging changes.
- Isolate test directories, ports, containers, networks, volumes, and connections. Use bounded readiness probes instead of fixed sleeps. Always clean up test-owned resources, including on failure.
- Run focused checks after the latest relevant edit. Broaden coverage when affected behavior requires it; avoid repeating unchanged passing checks. Documentation-only work needs link, structure, and whitespace checks, not dependency installation or application builds.
- Test platform-specific behavior on that platform or its CI runner. Record skipped, unavailable, and failing checks separately. A mock, successful compilation, or another OS passing cannot substitute for runtime verification.

## Completion requires evidence

Review the final diff against every acceptance criterion, including error paths, ownership, persistence, and unintended changes. Correct substantive findings and rerun affected checks. Label self-review accurately; never claim independent review that did not happen.

Mark work complete only when the requested behavior is implemented, required checks pass on the final relevant files, documentation and memory agree with the result, and temporary resources are cleaned up. Report an implementation with missing required verification as unverified or blocked, naming the exact missing evidence and next action.

The final handoff states what changed, links affected files, lists checks actually executed with their outcomes and platform, and identifies remaining limitations. Preserve revision/worktree context and evidence locations for nontrivial work. Never convert a planned, interrupted, skipped, or merely started check into a passing result. Do not commit, push, merge, or release without applicable authorization.
