# Startup screen UX redesign

Objective: implement the startup UX redesign (state-led hierarchy, simplified progress, diagnostics and accessibility) for the setup window without changing lifecycle behavior or native commands. Remaining acceptance is in docs/PLAN.md.

Acceptance: no idle/start flash before first status; one headline + icon agree per state; one primary action; step-based progress with plain activities; collapsed updates/logs/details; composed failure card with reassurance and recovery; completed tab ARIA pattern; log scroll-follow, placeholder removal, pause/clear semantics; tests cover the new display states.

Status (2026-12-21): done. Changed: src/copy.ts, src/main.ts, src/model.ts, src/style.css, tests/model.test.ts, tests/ui/setup.spec.ts, biome.json (noDescendingSpecificity off; light-dark id/class cascade triggers descending-specificity warnings that cannot be flattened).

Executed on macOS arm64 (this checkout): `pnpm format:check`, `pnpm lint` (biome + clippy), `tsc --noEmit`, `pnpm vitest run` (42 tests), `pnpm exec playwright test` (12 UI tests), `pnpm build` (vite + cargo dev). All passed. Real-Podman and native WebView runs were not exercised; the pre-redesign baseline was green on the same machine before edits.

Decisions: display state derives icon/title/supporting/busy in model.displayView; idle re-opened reads "Sandbox is running" (management mode) while a first-run idle auto-starts unchanged; failures show raw message inside the error card (not duplicated as the status line); unknown non-ownership failures get neutral session-safety copy; update summary reuses owned updateStates copy.

Next: none required; increment 4 (real users/platforms) needs a native build with a live controller and cannot run here.

## Addendum: Settings tab refactor (2026-12-21, same uncommitted tree)

Objective: every Settings-tab section collapsible; IP/address lists as tables. Done: Background mode, Network isolation (with inner disclosures for protected ranges, additional blocks, allowed services, CGNAT endpoints, pending migration) and the /data host-folder section wrapped in `<details>`; blocks/hosts/CGNAT/pending lists are now `<table>`s with column headers (Range | Address | Protocol | Ports | Label | Status) and icon action buttons (✕ remove, ⤓ convert; accessible names stay textual via JS-set labels). `renderList` removed; `removeButton`/`endpointCells` helpers added; `el<T>()` typed lookup added to main.ts. Verified on macOS arm64: biome, tsc, vitest 42, playwright 12, format, lint all pass; 360px screenshots reviewed.

Follow-up: `.setup` dropped its 600px cap so panels span the full (760px) window width; prose keeps a `max-width: 65ch` measure. Playwright 12 re-passed.

Gotchas found: closed `<details>` inside a closed parent report Playwright `isVisible() === false` even with valid rect — tests must open ancestor sections first (`openSettingsSection` helper in tests/ui/setup.spec.ts). `aria/details` groups expose no accessible name from a plain `<summary id>` text in Chromium; locate sections by id, not role+name. If port 1420 is occupied, run the tests using an isolated port rather than interrupting the existing server.
