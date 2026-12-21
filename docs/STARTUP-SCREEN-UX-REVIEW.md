# Startup screen UI/UX review

- Review date: December 21, 2026
- Audience: product, design, and implementation teams
- Primary user: a non-technical person who wants to open DSH Desktop and start working safely

## Executive summary

The startup screen has a sound functional foundation: it reports real lifecycle steps, preserves visible failures, provides cancellation, supports light and dark appearance, redacts authentication tokens from logs, and exposes narrow recovery actions for several first-run problems. Its main usability problem is not missing information; it is that too much information has equal visual weight.

The screen currently behaves like a setup and diagnostics console. A non-technical user instead needs one clear answer at a time:

1. What is happening?
2. Do I need to do anything?
3. Are my sessions safe?
4. What should I do if startup cannot continue?

The recommended direction is a state-led startup experience: one prominent status card, one primary action, a short human-readable progress summary, and collapsed technical details. Settings, two update systems, eight lifecycle rows, and live container logs should remain available, but should not compete with the startup task. These changes do not require altering lifecycle behavior, native commands, security boundaries, update behavior, or the automatic transition to the product window.

## Scope and evidence

This review is limited to the bundled setup/startup window. It does not review the container product UI or propose changes to runtime behavior.

The findings are based on:

- the rendered structure and state handling in [`src/main.ts`](../src/main.ts);
- current copy in [`src/copy.ts`](../src/copy.ts);
- current visual rules in [`src/style.css`](../src/style.css);
- lifecycle states and redacted log delivery in [`crates/controller/src/lifecycle.rs`](../crates/controller/src/lifecycle.rs);
- the 760 × 660 default window and 360 × 480 minimum in [`src-tauri/tauri.conf.json`](../src-tauri/tauri.conf.json);
- browser behavior tests in [`tests/ui/setup.spec.ts`](../tests/ui/setup.spec.ts); and
- the intended setup, progress, recovery, and platform behavior in [`docs/PLAN.md`](PLAN.md).

The existing browser tests pass and confirm that the page does not overflow horizontally at 380 pixels in light or dark appearance. That is useful baseline coverage, but it does not establish that the hierarchy, wording, progress feedback, keyboard interaction, or real native experience is understandable.

## What already works well

- The screen uses owned, stable labels rather than rendering arbitrary native text as markup.
- A visible alert persists after failed operations instead of disappearing on the next status poll.
- Startup steps reflect controller state and mark the step where startup failed.
- Cancel, retry/start, restart, and stop availability follow lifecycle state.
- Log lines are bounded, rendered as inert text, and have startup tokens redacted before they reach the UI.
- Light and dark modes, visible keyboard focus, a narrow layout, and text wrapping are already supported.
- Recovery work in the current working tree adds direct actions for Podman authorization, a missing compose helper, and a conflicting Podman machine.
- Security-sensitive network settings are separate from the main startup panel.

These should be preserved.

## Priority findings

| Priority | Finding                                                                                                                                                                                                                                                           | User impact                                                                                                                                                | Recommendation                                                                                                                                                                                                                                         |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| P0       | A false idle state is rendered before the first controller response. The page initially shows “Ready to start,” eight waiting steps, and a Start button, then automatically starts after `refresh()`.                                                             | The screen can flash between contradictory states and invites a click that is not needed. On a slower machine this looks broken or indecisive.             | Begin with a neutral “Opening DSH Desktop…” presentation until the first status response. Keep automatic startup unchanged; only defer the idle UI until status is known.                                                                              |
| P0       | The screen has no single dominant task. Status, eight steps, four lifecycle actions, two update actions, logs, and a tray explanation form one long column.                                                                                                       | Users must interpret an operations console before reaching the product. Important failures and actions can be separated vertically.                        | Make the current state and its one relevant action the primary region. Move updates and diagnostics into secondary disclosure sections.                                                                                                                |
| P0       | Failure presentation can contradict the status card. The indicator is always blue, and a controller connection failure can appear under “Ready to start.”                                                                                                         | Color and text imply normal readiness while the alert says startup cannot proceed. Trust drops at the moment reassurance is most important.                | Derive icon, color, title, and supporting text from one display state. A failure should produce one error card containing the error, data-safety reassurance, and action.                                                                              |
| P0       | Progress reports system internals rather than meaningful user progress. All eight rows are visible from the beginning and repeatedly say “waiting.”                                                                                                               | “Podman,” “container images,” “network isolation,” and “session volume” are unfamiliar. A long waiting checklist makes normal startup look risky and slow. | Show the active task in plain language plus “Step n of 8.” Put completed and upcoming technical steps in an expandable “Startup details” region.                                                                                                       |
| P1       | Raw container logs are permanently open and receive a full-height panel.                                                                                                                                                                                          | Technical output becomes the visual conclusion of the startup journey and may alarm or distract users who cannot act on it.                                | Collapse logs by default under “Technical details.” In failure states, open a concise troubleshooting summary first and leave raw logs one level deeper.                                                                                               |
| P1       | Failure messages describe the system more often than the user’s next step. Recovery buttons are visually separate from the alert and generic failures fall back to “Start sandbox.”                                                                               | Users must translate terms such as Podman, compose helper, runtime, WebView, or machine slot before deciding what to do.                                   | Use a three-part failure pattern: plain title, one-sentence explanation/reassurance, primary action. Keep technical code/message in details. Rename retry actions to the actual intent, such as “Try again.”                                           |
| P1       | Updates occupy the main startup flow and use two implementation concepts: “container updates” and “desktop app update.”                                                                                                                                           | Users may not understand which update matters, why one control is disabled, or whether starting is safe.                                                   | Group both under one collapsed “Updates” section. Show a single summary such as “Up to date,” “Update ready,” or “Couldn’t check.” Reveal the two components only on expansion.                                                                        |
| P1       | Buttons have equal visual weight. Start, update, pause, clear, stop, and recovery controls share the same outlined treatment. Disabled buttons also use a progress cursor even when no work is occurring.                                                         | The next action is not visually obvious, especially in failure and ready states.                                                                           | Introduce primary, secondary, quiet, and destructive button styles. Reserve the filled primary style for the one recommended action. Use the default cursor for unavailable controls and a progress treatment only for an operation actually underway. |
| P1       | The setup screen mixes startup and management modes. When reopened while running, the same hierarchy still emphasizes lifecycle steps and logs.                                                                                                                   | A user checking status after startup sees setup history instead of a concise “running” control center.                                                     | Keep the same features but change visibility by phase. During startup show progress; when ready show running status and Stop/Restart, with completed steps hidden under details.                                                                       |
| P2       | The product promise is abstract and technical: “Your sessions stay in a private sandbox volume.”                                                                                                                                                                  | “Sandbox volume” does not tell a new user what the app protects or what will happen next.                                                                  | Use benefit-led copy, for example: “Starting a protected workspace for your sessions.” Put storage terminology in details or Settings.                                                                                                                 |
| P2       | Release text is unlabeled and implementation-shaped.                                                                                                                                                                                                              | A raw release string near status can be mistaken for an error or ignored.                                                                                  | Hide it during normal startup or label it “Version” inside details. Surface it prominently only when it helps explain an update or rollback.                                                                                                           |
| P2       | The tab implementation lacks complete tab semantics and conventional keyboard behavior. The tab panels are not labelled by their tabs, tabs do not expose `aria-controls`, and arrow-key movement is not implemented. Busy state is not exposed with `aria-busy`. | Screen-reader and keyboard users receive a less predictable experience.                                                                                    | Complete the ARIA tab pattern, announce progress changes without repeating the whole checklist, expose busy state, and move focus to the failure heading when startup stops.                                                                           |
| P2       | The log viewer always scrolls to the newest line and leaves the “No container output yet” placeholder in place when later lines arrive. Pause has no initial `aria-pressed="false"`.                                                                              | Reading an earlier line is difficult; empty and non-empty messages can conflict; assistive state is incomplete.                                            | Remove the placeholder on first output, auto-follow only while the user is already at the bottom, show “New messages” when not following, and initialize toggle state semantically.                                                                    |

## Recommended information architecture

The screen should reveal information in this order:

1. **Identity and promise** — compact product name and one plain-language sentence.
2. **Current status** — the only prominent card, with status icon, current action, concise supporting message, and progress.
3. **Relevant action** — at most one primary action, with Cancel or a safe secondary action when applicable.
4. **Startup details** — collapsed by default; includes all eight existing lifecycle steps.
5. **Updates** — collapsed summary; expands to the existing container and desktop update controls.
6. **Technical details** — collapsed logs and version information.
7. **Settings** — remains accessible, but visually secondary to the automatic startup journey.

At the default 760 × 660 window size, the user should see the product identity, complete status card, current progress, and current action without scrolling. Scrolling should be necessary only after the user deliberately expands details.

## Proposed startup layout

```text
┌─────────────────────────────────────────────────────────┐
│ DSH Desktop                                  Settings   │
│ Starting a protected workspace for your sessions.      │
│                                                         │
│ ┌─────────────────────────────────────────────────────┐ │
│ │  ◌  Getting your workspace ready                   │ │
│ │     Checking the secure runtime                    │ │
│ │                                                     │ │
│ │     ████████████░░░░░░  Step 2 of 8                │ │
│ │     This can take a few minutes the first time.     │ │
│ └─────────────────────────────────────────────────────┘ │
│                                                         │
│ [ Cancel ]                                             │
│                                                         │
│ ▸ Startup details                                      │
│ ▸ Updates · No action needed                           │
│ ▸ Technical details                                    │
└─────────────────────────────────────────────────────────┘
```

The progress bar is a summary of the existing discrete steps, not a promise of elapsed time. If progress cannot be represented honestly, retain “Step n of 8” and use an indeterminate activity indicator for the active step.

## State-by-state content model

| State               | Primary title                 | Supporting message                                                       | Primary/secondary action                                             | Default detail visibility                        |
| ------------------- | ----------------------------- | ------------------------------------------------------------------------ | -------------------------------------------------------------------- | ------------------------------------------------ |
| Before first status | Opening DSH Desktop…          | Connecting to the desktop service.                                       | None                                                                 | All collapsed                                    |
| Provisioning        | Getting your workspace ready  | Checking the secure runtime. This can take a few minutes the first time. | Cancel                                                               | Startup details available                        |
| Importing           | Preparing the app             | Verifying the files needed to run safely.                                | Cancel                                                               | Startup details available                        |
| Starting            | Almost ready                  | Starting your protected workspace.                                       | Cancel                                                               | Startup details available                        |
| Recovering          | Restoring your sessions       | Returning to the last working version. Do not close the app.             | None, unless cancellation is safe                                    | Startup details expanded                         |
| Ready               | Your workspace is ready       | DSH Desktop will open automatically.                                     | None                                                                 | All collapsed                                    |
| Ready when reopened | Sandbox is running            | Your sessions are available and protected.                               | Restart; Stop as secondary                                           | Management details collapsed                     |
| Stopping            | Closing safely…               | Saving state and stopping the sandbox.                                   | None                                                                 | Startup details available                        |
| Recoverable failure | Action needed                 | Plain-language cause plus explicit statement about session safety.       | Context-specific recovery action; Try again as secondary where valid | Troubleshooting summary expanded                 |
| Other failure       | We couldn’t start DSH Desktop | Your sessions were not deleted. Review details or try again.             | Try again                                                            | Failed step and troubleshooting summary expanded |

“Do not close the app” should be used only if closing would genuinely interrupt recovery or create risk. Otherwise prefer neutral status copy.

## Failure and recovery design

Failures should appear as a single composed region, not a normal blue status card followed by a separate red paragraph and separate button.

```text
┌─────────────────────────────────────────────────────────┐
│  !  Finish installing Podman                            │
│     DSH Desktop needs this secure runtime to start.     │
│     Your sessions and settings are safe.                │
│                                                         │
│     [ Continue installation ]   [ Try again ]            │
│                                                         │
│     ▾ What happened                                     │
│       Technical message, failed step, version, logs     │
└─────────────────────────────────────────────────────────┘
```

Guidelines:

- Lead with the user task, not the error code.
- Say whether sessions, settings, or the running workspace were affected.
- Present only actions that are valid for the current stable failure code.
- Keep destructive or externally disruptive actions explicit. For example, “Stop the other Podman machine” should explain that another Podman workload will be paused before the click is confirmed.
- Show operating-system authorization or reboot instructions as numbered steps when they are required.
- Preserve the current rule that native error text and logs cannot expose authentication tokens.
- Keep the failed lifecycle step visible in details so support can identify where startup stopped.

## Progress and feedback

The screen should use three feedback levels:

### 1. User summary

A short, stable sentence describes the outcome that matters: “Preparing the app,” “Almost ready,” or “Your sessions were restored.” Avoid changing the headline every second.

### 2. Current activity

A more specific line reflects the active existing lifecycle step. Translate only presentation language; do not merge or change controller steps. Suggested labels:

| Existing step | User-facing current activity   | Technical label in details     |
| ------------- | ------------------------------ | ------------------------------ |
| `podman`      | Checking the secure runtime    | Checking Podman runtime        |
| `images`      | Verifying required app files   | Loading container images       |
| `policy`      | Applying security settings     | Applying network isolation     |
| `session`     | Preparing your sessions        | Preparing session volume       |
| `containers`  | Starting the workspace         | Starting containers            |
| `isolation`   | Verifying protection           | Verifying isolation            |
| `health`      | Checking that the app is ready | Waiting for application health |
| `ready`       | Ready                          | Sandbox ready                  |

### 3. Technical evidence

The existing checklist and log feed support troubleshooting. Keep them available but visually subordinate. Completed rows can collapse into “6 completed steps”; the running or failed row remains visible.

Do not show a percentage based on time. First-run runtime setup, image loading, OS authorization, and health checks have different durations across platforms. Step-based progress is more honest.

## Logging and diagnostics

Rename “Container logs” to “Technical details” at the disclosure level. Inside it, separate:

- **Startup history:** timestamped, friendly events derived from known controller steps.
- **Diagnostic log:** the existing redacted controller/compose/container lines in monospace.

Recommended behavior:

- Keep the section collapsed during normal startup and while running.
- Automatically expose the friendly history when a step fails; do not automatically expose raw output.
- Translate source badges where possible: “Desktop,” “Runtime,” and “App,” while retaining raw source names in copied diagnostics.
- Add timestamps or elapsed time so a user or support person can tell whether progress is active.
- Preserve the user’s scroll position. Follow new output only when the viewer is already at the bottom.
- Replace “Pause” with “Pause live updates” and show a clear paused state. Pausing should not imply that startup itself is paused.
- Replace “Clear” with “Clear view” so users understand it does not erase system records or fix an error.
- Offer “Copy diagnostics” only from the technical section. Copied output must use the same redacted source and should include app version, platform, lifecycle state, and failed step without tokens, credentials, private policy values, or bearer URLs.
- On successful startup, retain recent details for the reopened setup window, but summarize them rather than leaving an empty 180-pixel panel.

## Visual design guidance

- Use a filled primary button for the recommended next action. Use outline or text buttons for Cancel, details, and secondary actions.
- Replace the static blue dot with state-specific iconography and text: activity spinner, success check, warning symbol, or error symbol. Do not rely on color alone.
- Reduce the header’s vertical footprint. “Sandbox desktop” and “DSH Desktop” currently duplicate identity without helping the startup task.
- Use a restrained maximum line length of approximately 60–70 characters for instructions and failure explanations.
- Keep at least 44 × 44 pixel effective targets on touch-capable Windows devices.
- Make the primary card visually stable across state changes to reduce perceived flashing and layout shift.
- Respect reduced-motion preferences; any spinner or progress animation should stop or simplify under `prefers-reduced-motion`.
- Keep light/dark system adaptation, but verify text, borders, disabled controls, warning backgrounds, and focus rings against WCAG 2.2 AA contrast rather than relying on visual inspection alone.

## Accessibility requirements

- Use one `role="status"` region for non-error progress and one `role="alert"` only for failures requiring attention.
- Apply `aria-busy="true"` to the startup region during an active operation.
- Announce only the changed current activity, not all eight step rows on every poll.
- When startup fails, move programmatic focus to the error heading or primary recovery action after the alert is announced.
- Implement the complete tab pattern: `aria-controls`, `aria-labelledby`, one selected tab in the tab sequence, and Left/Right arrow navigation.
- Give the progress summary an accessible name and value such as “Startup progress, step 3 of 8.”
- Ensure spinner/check/error graphics are accompanied by text.
- Initialize the log pause toggle with `aria-pressed="false"`, and do not use a live log region for high-frequency raw output.
- Confirm the real Tauri WebView behavior with VoiceOver on macOS, Narrator on Windows, and an appropriate Linux screen reader; browser-only tests are insufficient.

## Recommended implementation sequence

### Increment 1 — remove contradiction and establish hierarchy

- Add the pre-status “Opening DSH Desktop…” presentation.
- Make status icon/color/title consistent with lifecycle state.
- Establish primary and secondary button styles.
- Group failure copy and recovery action in one card.
- Keep updates and raw logs collapsed by default.

This produces the largest usability improvement without changing native data or commands.

### Increment 2 — simplify progress and language

- Add plain-language current activity and step count.
- Move the existing full checklist into Startup details.
- Replace technical startup and recovery copy with the content model above.
- Show explicit session-safety reassurance in error and rollback states.

### Increment 3 — improve diagnostics and accessibility

- Add friendly timestamped startup history above raw logs.
- Fix empty-state removal, scroll-follow behavior, pause semantics, and copied redacted diagnostics.
- Complete tab, busy, focus, live-region, reduced-motion, contrast, and real-WebView accessibility checks.

### Increment 4 — validate with target users and platforms

- Test clean first run, warm start, authorization, reboot-required, offline, update-ready, rollback, cancellation, and container-stopped flows.
- Observe at least five non-technical users attempting first launch without prompting. Measure whether they can state what is happening and identify the next action.
- Repeat on supported macOS, Windows, and Linux installations because OS authorization and WebView behavior differ.

## Acceptance criteria for a redesign

- No idle/start controls flash before the first real status is known.
- At every lifecycle state, one headline and one visual status agree.
- At most one recommended primary action is visible.
- The current activity and action fit without scrolling at 760 × 660 and 360 × 480, at 200% text zoom.
- All existing lifecycle steps, updates, settings, controls, and redacted logs remain accessible.
- Normal startup does not expose raw logs by default.
- Every recoverable failure presents a plain-language explanation, impact on sessions, and valid next action in one region.
- Nonrecoverable failures offer a clear retry path and technical details.
- Update failures do not visually imply that the current running session failed.
- Keyboard-only and screen-reader users can operate tabs, actions, disclosures, and logs with predictable focus.
- Automated tests cover every display state and narrow/light/dark layouts; real Tauri checks cover native focus, accessibility, and OS authorization flows.
- Startup tokens, credentials, private network policy values, and bearer URLs never appear in visible or copied diagnostics.

## Success measures

- At least 90% of first-run participants identify the current state and next action without assistance.
- Median time to choose the correct recovery action is under 15 seconds after an error appears.
- Fewer than 10% of participants open raw technical logs during a successful startup.
- No participant interprets “Pause live updates” or “Clear view” as pausing startup or deleting sessions.
- Support reports include the failed step and redacted diagnostics without requiring users to find container-specific terminology.

The central design principle is progressive disclosure: reassure first, guide second, diagnose third. The application can preserve every existing control and all diagnostic depth while making the default path feel like opening a protected desktop app rather than administering a container runtime.
