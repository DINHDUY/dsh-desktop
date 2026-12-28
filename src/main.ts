import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { copy } from "./copy";
import {
  type AllowedEndpointEntry,
  absoluteFolderPath,
  actions,
  dataMountView,
  defaultPolicy,
  displayView,
  type EndpointProtocol,
  isCgnat,
  type LogEntry,
  mountRowState,
  type NamedMount,
  type PolicyDraft,
  parsePorts,
  recoveryAction,
  type Status,
  stepProgress,
  updateText,
  validBlock,
  validEndpoint,
  validMountName,
} from "./model";
import "./style.css";

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing startup root");
root.innerHTML = `<section class="setup">
<header class="header"><h1 id="title"></h1></header>
<p class="subtitle" id="subtitle"></p>
<nav class="tabs" role="tablist" aria-label="Setup sections">
<button id="tab-sandbox" role="tab" type="button" aria-controls="panel-sandbox"></button>
<button id="tab-settings" role="tab" type="button" aria-controls="panel-settings"></button>
</nav>
<div id="panel-sandbox" role="tabpanel" aria-labelledby="tab-sandbox" tabindex="0">
<div class="notice" id="status-card">
<span class="indicator" id="status-icon" aria-hidden="true"></span>
<div class="notice-body">
<h2 id="phase"></h2>
<p class="supporting" id="supporting" role="status"></p>
<div id="activity-row">
<p class="activity" id="activity"></p>
<div class="progress">
<div class="progress-track" id="progress" role="progressbar" aria-labelledby="startup-progress-label"><span class="progress-fill" id="progress-fill"></span></div>
<span class="policy-note" id="startup-progress-label"></span>
</div>
</div>
<p class="policy-note" id="release-label" hidden></p>
<div id="failure-extra" hidden>
<p id="error" role="alert" hidden></p>
<p class="policy-note" id="session-safe" hidden></p>
<div class="actions failure-actions">
<button id="recover" type="button" class="primary" hidden></button>
<button id="retry" type="button" hidden></button>
</div>
<details id="what-happened">
<summary id="what-happened-title"></summary>
<p id="failure-message" hidden></p>
</details>
</div>
</div>
</div>
<div class="actions"><button id="start" type="button" class="primary"></button><button id="restart" type="button" class="primary" hidden></button><button id="stop" type="button" class="quiet" hidden></button><button id="cancel" type="button"></button></div>
<details class="disclosure" id="startup-details">
<summary id="startup-details-summary"></summary>
<ol class="steps" id="steps"></ol>
</details>
<details class="disclosure" id="updates-disclosure">
<summary><span id="updates-title"></span> · <span id="updates-summary"></span></summary>
<p id="updates" aria-live="polite"></p>
<div class="actions"><button id="check" type="button"></button><button id="native-update" type="button"></button></div>
</details>
<details class="disclosure" id="technical-details">
<summary id="technical-details-title"></summary>
<div class="actions log-actions"><button id="logs-pause" type="button" aria-pressed="false"></button><button id="logs-clear" type="button"></button><button id="logs-copy" type="button"></button><span class="policy-note" id="logs-status" role="status" aria-live="polite"></span></div>
<div class="log-list" id="log-list" role="log" aria-live="off" tabindex="0"></div>
</details>
<p class="policy-note" id="minimized-hint"></p>
</div>
<div id="panel-settings" role="tabpanel" hidden>
<details class="settings-section" id="background-section">
<summary id="background-title"></summary>
<label class="background"><input id="background" type="checkbox"><span id="background-copy"></span></label>
</details>
<details class="settings-section" id="policy-section">
<summary id="policy-summary"></summary>
<p class="policy-summary" id="policy-summary-note"></p>
<details class="disclosure" id="protected-disclosure">
<summary id="protected-title"></summary>
<ul class="policy-list" id="protected-list"></ul>
<p class="policy-note" id="protected-note"></p>
</details>
<details class="disclosure" id="blocks-disclosure">
<summary id="blocks-label"></summary>
<table class="policy-table"><thead><tr>
<th class="policy-table-ports" id="blocks-col-range" scope="col"></th><th class="policy-table-action" scope="col"><span class="visually-hidden" id="blocks-col-action"></span></th>
</tr></thead><tbody id="blocks-list"></tbody></table>
<div class="policy-row"><input id="block-input" type="text" autocomplete="off"><button id="add-block" type="button"></button></div>
</details>
<details class="disclosure" id="hosts-disclosure">
<summary id="hosts-label"></summary>
<p class="policy-note" id="hosts-intro"></p>
<table class="policy-table"><thead><tr>
<th id="hosts-col-address" scope="col"></th><th id="hosts-col-protocol" scope="col"></th><th class="policy-table-ports" id="hosts-col-ports" scope="col"></th><th id="hosts-col-label" scope="col"></th><th class="policy-table-action" scope="col"><span class="visually-hidden" id="hosts-col-action"></span></th>
</tr></thead><tbody id="hosts-list"></tbody></table>
<div class="policy-row"><input id="host-input" type="text" autocomplete="off"><select id="host-protocol"><option value="TCP">TCP</option><option value="UDP">UDP</option></select><input id="host-ports" type="text" autocomplete="off"><input id="label-input" type="text" autocomplete="off"><button id="add-host" type="button"></button></div>
</details>
<details class="disclosure" id="cgnat-disclosure">
<summary id="cgnat-label"></summary>
<p class="policy-note" id="cgnat-intro"></p>
<table class="policy-table"><thead><tr>
<th id="cgnat-col-address" scope="col"></th><th id="cgnat-col-protocol" scope="col"></th><th class="policy-table-ports" id="cgnat-col-ports" scope="col"></th><th id="cgnat-col-label" scope="col"></th><th class="policy-table-action" scope="col"><span class="visually-hidden" id="cgnat-col-action"></span></th>
</tr></thead><tbody id="cgnat-list"></tbody></table>
<p class="policy-warning" id="cgnat-warning"></p>
<div class="policy-row"><input id="cgnat-input" type="text" autocomplete="off"><select id="cgnat-protocol"><option value="TCP">TCP</option><option value="UDP">UDP</option></select><input id="cgnat-ports" type="text" autocomplete="off"><input id="cgnat-label-input" type="text" autocomplete="off"><button id="add-cgnat" type="button"></button></div>
</details>
<details class="disclosure" id="pending-disclosure" hidden>
<summary id="pending-label"></summary>
<p class="policy-note" id="pending-intro"></p>
<table class="policy-table"><thead><tr>
<th id="pending-col-address" scope="col"></th><th class="policy-table-ports" id="pending-col-status" scope="col"></th><th class="policy-table-action" scope="col"><span class="visually-hidden" id="pending-col-action"></span></th>
</tr></thead><tbody id="pending-list"></tbody></table>
</details>
<p class="policy-warning" id="allowlist-warning"></p>
<p id="policy-error" role="alert" hidden></p>
<p class="policy-note" id="restart-required" role="status" hidden></p>
<div class="actions"><button id="save-policy" type="button" class="primary"></button><button id="reset-policy" type="button"></button></div>
</details>
<details class="settings-section" id="mount-section">
<summary id="data-mount-title"></summary>
<p class="policy-intro" id="data-mount-intro"></p>
<div class="mount-restart-row" id="mount-restart-row"><p class="policy-note" id="mount-current" role="status"></p><button id="mount-restart" class="mount-icon" type="button" hidden></button></div>
<div class="mount-table-wrap"><table class="policy-table mount-table" id="mount-table" hidden>
<caption class="visually-hidden" id="mount-table-caption"></caption>
<thead><tr><th id="mount-col-container" scope="col"></th><th id="mount-col-local" scope="col"></th><th id="mount-col-status" scope="col"></th><th scope="col">Mount</th><th scope="col">Unmount</th></tr></thead>
<tbody id="mount-list"></tbody></table></div>
<p class="policy-note" id="named-mount-unavailable" hidden></p>
<p id="mount-error" role="alert" hidden></p>
</details>
</div>
</section>`;
/** Narrow the generic helper to a known element type at call sites. */
function el<T extends keyof HTMLElementTagNameMap>(
  id: string,
): HTMLElementTagNameMap[T] {
  return element(id);
}
function element<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing setup element ${id}`);
  return node as T;
}
element("title").textContent = copy.title;
element("subtitle").textContent = copy.subtitle;
element("background-copy").textContent = copy.background;
for (const key of ["start", "restart", "stop", "cancel", "tryAgain"] as const)
  element(key === "tryAgain" ? "retry" : key).textContent = copy[key];
element("what-happened-title").textContent = copy.whatHappened;
element("updates-title").textContent = copy.updatesSection;
element("technical-details-title").textContent = copy.technicalDetails;
element("logs-copy").textContent = copy.logsCopy;
element("check").textContent = copy.updates;
element("native-update").textContent = copy.nativeUpdate;
element("native-update").textContent = copy.nativeUpdate;
element("policy-summary").textContent = copy.networkIsolation;
element("policy-summary-note").textContent = copy.policySummaryNote;
element("background-title").textContent = copy.backgroundSection;
element("protected-title").textContent = copy.protectedRanges;
element("protected-note").textContent = copy.protectedNote;
element("blocks-label").textContent = copy.additionalBlocks;
element("add-block").textContent = copy.addBlock;
element<HTMLInputElement>("block-input").placeholder = copy.blockPlaceholder;
element("hosts-label").textContent = copy.allowedEndpointServices;
element("hosts-intro").textContent = copy.endpointIntro;
element("add-host").textContent = copy.addEndpoint;
element<HTMLInputElement>("host-input").placeholder =
  copy.endpointAddressPlaceholder;
element<HTMLInputElement>("host-ports").placeholder =
  copy.endpointPortsPlaceholder;
element<HTMLInputElement>("label-input").placeholder = copy.labelPlaceholder;
element("cgnat-label").textContent = copy.cgnatEndpointServices;
element("cgnat-intro").textContent = copy.cgnatIntro;
element("cgnat-warning").textContent = copy.cgnatWarning;
element("add-cgnat").textContent = copy.addCgnatEndpoint;
element<HTMLInputElement>("cgnat-input").placeholder =
  copy.cgnatEndpointPlaceholder;
element<HTMLInputElement>("cgnat-ports").placeholder =
  copy.endpointPortsPlaceholder;
element<HTMLInputElement>("cgnat-label-input").placeholder =
  copy.labelPlaceholder;
element("blocks-col-range").textContent = copy.colRange;
element("blocks-col-action").textContent = copy.colAction;
element("hosts-col-address").textContent = copy.colAddress;
element("hosts-col-protocol").textContent = copy.colProtocol;
element("hosts-col-ports").textContent = copy.colPorts;
element("hosts-col-label").textContent = copy.colLabel;
element("hosts-col-action").textContent = copy.colAction;
element("cgnat-col-address").textContent = copy.colAddress;
element("cgnat-col-protocol").textContent = copy.colProtocol;
element("cgnat-col-ports").textContent = copy.colPorts;
element("cgnat-col-label").textContent = copy.colLabel;
element("cgnat-col-action").textContent = copy.colAction;
element("pending-label").textContent = copy.pendingMigration;
element("pending-intro").textContent = copy.pendingMigrationIntro;
element("pending-col-address").textContent = copy.colAddress;
element("pending-col-status").textContent = copy.colStatus;
element("pending-col-action").textContent = copy.colAction;
element("allowlist-warning").textContent = copy.allowlistWarning;
element("restart-required").textContent = copy.restartRequired;
element("save-policy").textContent = copy.savePolicy;
element("reset-policy").textContent = copy.resetPolicy;
element("tab-sandbox").textContent = copy.tabSandbox;
element("tab-settings").textContent = copy.tabSettings;
element("logs-clear").textContent = copy.logsClear;
element("minimized-hint").textContent = copy.minimizedHint;
element("data-mount-title").textContent = copy.dataMount;
element("data-mount-intro").textContent = copy.dataMountChecking;
element("mount-table-caption").textContent = copy.dataMountTable;
element("mount-col-local").textContent = copy.dataMountLocalColumn;
element("mount-col-container").textContent = copy.dataMountContainerColumn;
element("mount-col-status").textContent = copy.dataMountStatusColumn;
element("named-mount-unavailable").textContent = copy.namedMountUnavailable;

/** Until the first native status lands, the interface presents a neutral
 * opening state — never the idle-ready controls, which would invite a click
 * the user does not need. */
let opened = false;
let status: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
  restart_required: false,
  steps: [],
};
interface PolicyViewEndpoint {
  address: string;
  protocol: string;
  ports: number[];
  label: string | null;
}
interface PendingExceptionView {
  address: string;
  label: string | null;
  unnecessary: boolean;
}
interface PolicyView {
  protected: string[];
  additionalBlocks: string[];
  allowedEndpoints: PolicyViewEndpoint[];
  cgnatEndpoints: PolicyViewEndpoint[];
  pendingExceptions: PendingExceptionView[];
  migratedFromIpOnly: boolean;
}
let policy: PolicyDraft = structuredClone(defaultPolicy);
let policyDirty = false;
let entryWarning = false;
let pendingExceptions: PendingExceptionView[] = [];
function policyInvalid(): boolean {
  const blocksOk = policy.additionalBlocks.every(validBlock);
  // Draft endpoints are always valid by construction (validated on add), but
  // keep the check so a corrupted draft cannot reach the native controller.
  const endpointsOk = [
    ...policy.allowedEndpoints,
    ...policy.cgnatEndpoints,
  ].every((endpoint) =>
    validEndpoint(
      endpoint.address,
      endpoint.protocol,
      endpoint.ports.join(","),
      policy.cgnatEndpoints.includes(endpoint),
    ),
  );
  const invalid = !blocksOk || !endpointsOk || entryWarning;
  element("policy-error").hidden = !invalid;
  element("policy-error").textContent = invalid ? copy.policyInvalid : "";
  return !blocksOk || !endpointsOk;
}
function renderPolicy() {
  element("restart-required").hidden = !status.restart_required;
  element<HTMLButtonElement>("save-policy").disabled =
    pending || policyInvalid();
  element<HTMLButtonElement>("reset-policy").disabled = pending;
  element<HTMLInputElement>("block-input").disabled = pending;
  for (const id of [
    "host-input",
    "host-protocol",
    "host-ports",
    "label-input",
    "cgnat-input",
    "cgnat-protocol",
    "cgnat-ports",
    "cgnat-label-input",
  ] as const)
    element<HTMLInputElement>(id).disabled = pending;
  for (const id of ["add-block", "add-host", "add-cgnat"] as const)
    element<HTMLButtonElement>(id).disabled = pending;
  policyInvalid();
}
function removeButton(onClick: () => void): HTMLButtonElement {
  const remove = document.createElement("button");
  remove.type = "button";
  remove.className = "policy-remove";
  remove.textContent = copy.remove;
  remove.addEventListener("click", onClick);
  return remove;
}
function renderProtected(protectedRanges: string[]) {
  const list = element("protected-list");
  list.replaceChildren();
  for (const route of protectedRanges) {
    const item = document.createElement("li");
    item.textContent = route.split(",")[0] ?? route;
    const badge = document.createElement("span");
    badge.className = "policy-badge";
    badge.textContent = copy.protectedBadge;
    item.append(" ", badge);
    list.append(item);
  }
}
function renderBlocks() {
  const list = el<"tbody">("blocks-list");
  list.replaceChildren();
  for (const [index, block] of policy.additionalBlocks.entries()) {
    const row = list.insertRow();
    row.insertCell().textContent = block;
    const action = row.insertCell();
    action.className = "policy-table-action";
    action.append(
      removeButton(() => {
        policy.additionalBlocks.splice(index, 1);
        policyDirty = true;
        renderBlocks();
        renderPolicy();
      }),
    );
  }
}
function endpointCells(
  row: HTMLTableRowElement,
  endpoint: AllowedEndpointEntry,
) {
  row.insertCell().textContent = endpoint.address;
  row.insertCell().textContent = endpoint.protocol;
  row.insertCell().textContent = endpoint.ports.join(", ");
  row.insertCell().textContent = endpoint.label;
}
function renderHosts() {
  const list = el<"tbody">("hosts-list");
  list.replaceChildren();
  for (const [index, endpoint] of policy.allowedEndpoints.entries()) {
    const row = list.insertRow();
    endpointCells(row, endpoint);
    const action = row.insertCell();
    action.className = "policy-table-action";
    action.append(
      removeButton(() => {
        policy.allowedEndpoints.splice(index, 1);
        policyDirty = true;
        renderHosts();
        renderPolicy();
      }),
    );
  }
}
function renderCgnatHosts() {
  const list = el<"tbody">("cgnat-list");
  list.replaceChildren();
  for (const [index, endpoint] of policy.cgnatEndpoints.entries()) {
    const row = list.insertRow();
    endpointCells(row, endpoint);
    const action = row.insertCell();
    action.className = "policy-table-action";
    action.append(
      removeButton(() => {
        policy.cgnatEndpoints.splice(index, 1);
        policyDirty = true;
        renderCgnatHosts();
        renderPolicy();
      }),
    );
  }
}
/** Legacy IP-only entries stay listed but disabled until re-entered as
 * endpoints; there is no automatic conversion. "Convert" only pre-fills the
 * endpoint form with a suggested TCP 443 port; the user confirms explicitly. */
function renderPending() {
  const list = el<"tbody">("pending-list");
  list.replaceChildren();
  for (const entry of pendingExceptions) {
    const row = list.insertRow();
    row.insertCell().textContent = entry.address;
    row.insertCell().textContent = entry.unnecessary
      ? copy.pendingUnnecessary
      : (entry.label ?? "");
    const action = row.insertCell();
    action.className = "policy-table-action";
    if (!entry.unnecessary) {
      const promote = document.createElement("button");
      promote.type = "button";
      promote.className = "policy-promote";
      promote.textContent = copy.pendingPromote;
      promote.addEventListener("click", () => {
        const cgnat = isCgnat(entry.address);
        const fill = (id: string, value: string) => {
          element<HTMLInputElement>(id).value = value;
        };
        fill(cgnat ? "cgnat-input" : "host-input", entry.address);
        fill(cgnat ? "cgnat-protocol" : "host-protocol", "TCP");
        fill(cgnat ? "cgnat-ports" : "host-ports", "443");
        fill(cgnat ? "cgnat-label-input" : "label-input", entry.label ?? "");
        entryWarning = false;
        policyInvalid();
        element<HTMLInputElement>(cgnat ? "cgnat-ports" : "host-ports").focus();
      });
      action.append(promote);
    }
  }
  el<"details">("pending-disclosure").hidden = pendingExceptions.length === 0;
}
function renderSteps() {
  const list = element("steps");
  list.replaceChildren();
  // Older native shells may omit steps; fall back to the owned order.
  const entries = status.steps?.length
    ? status.steps
    : Object.keys(copy.steps).map((id) => ({
        id: id as (typeof copy.steps)[keyof typeof copy.steps],
        state: "pending" as const,
      }));
  for (const entry of entries) {
    const item = document.createElement("li");
    item.className = `step step-${entry.state}`;
    const label = document.createElement("span");
    const state = Object.hasOwn(copy.stepStates, entry.state)
      ? copy.stepStates[entry.state as keyof typeof copy.stepStates]
      : copy.stepStates.pending;
    label.textContent = `${Object.hasOwn(copy.steps, entry.id) ? copy.steps[entry.id as keyof typeof copy.steps] : entry.id} — ${state}`;
    item.append(label);
    list.append(item);
  }
}
let pending = false;
let operationFailure: Status["failure"] = null;
/** Phase in which a real startup is underway, including a re-opened window. */
function startupUnderway(): boolean {
  if (!opened || operationFailure !== null) return false;
  const steps = status.steps ?? [];
  if (steps.length === 0 || status.phase === "failed") return false;
  const pendingCount = steps.filter(
    (entry) => entry.state === "pending",
  ).length;
  // A completed startup reports all steps done; that is not startup progress.
  return (
    status.failure === null &&
    (status.phase !== "idle" ||
      (pendingCount > 0 && steps.some((entry) => entry.state !== "done")))
  );
}
function renderProgress(show: boolean) {
  element("activity-row").hidden = !show;
  if (!show) return;
  const progress = stepProgress(status, pending);
  const label = `${copy.startupProgressLabel} · ${copy.stepOfEight(progress.current)}`;
  element("progress").setAttribute("aria-label", label);
  element("progress").setAttribute("aria-valuemin", "0");
  element("progress").setAttribute("aria-valuemax", String(progress.total));
  element("progress").setAttribute("aria-valuenow", String(progress.done));
  element("progress-fill").style.width = `${
    (progress.done / Math.max(progress.total, 1)) * 100
  }%`;
  element("startup-progress-label").textContent = label;
}
function render() {
  const enabled = actions(status);
  const failure = status.failure ?? operationFailure;
  const view = opened
    ? displayView({ ...status, failure })
    : {
        icon: "activity" as const,
        title: copy.states.opening.title,
        supporting: copy.states.opening.supporting,
        busy: false,
      };
  element("phase").textContent = view.title;
  element("status-card").dataset.state = view.icon;
  // The supporting sentence is the plain-language explanation in every
  // state, including failures, where it sits beside the technical alert.
  element("supporting").textContent = view.supporting;
  // The composed failure region carries the raw message plus the failed
  // step so support can see where startup stopped.
  const failedEntry = (status.steps ?? []).find(
    (entry) => entry.state === "failed",
  );
  const failedStepText =
    failedEntry === undefined
      ? null
      : Object.hasOwn(copy.steps, failedEntry.id)
        ? copy.steps[failedEntry.id as keyof typeof copy.steps]
        : failedEntry.id;
  const message = element("failure-message");
  message.hidden = failure === null;
  message.textContent =
    failure === null
      ? ""
      : `${failure.message}${
          failedStepText !== null
            ? ` — ${copy.failedStepLabel}: ${failedStepText}`
            : ""
        }`;
  const whatHappened = element<HTMLDetailsElement>("what-happened");
  whatHappened.open = failure !== null;
  // The release string stays in technical details; the setup panel shows it
  // only when it explains a state, labeled so it never reads as an error.
  const releaseLabel = element("release-label");
  releaseLabel.hidden = !(opened && status.restart_required && status.release);
  releaseLabel.textContent = `Version ${status.release ?? ""}`;
  element("error").hidden = failure === null;
  element("error").textContent = failure?.message ?? "";
  const recovery = failure === null ? null : recoveryAction(failure);
  const recover = element<HTMLButtonElement>("recover");
  recover.hidden = !opened || recovery === null;
  recover.textContent = recovery?.label ?? "";
  recover.disabled = pending;
  element("failure-extra").hidden = failure === null;
  const sessionSafe = element("session-safe");
  const showSafe =
    opened &&
    failure !== null &&
    failure.code !== "cleanup_failed" &&
    failure.code !== "controller";
  sessionSafe.hidden = !showSafe;
  sessionSafe.textContent =
    failure === null
      ? ""
      : Object.hasOwn(copy.failures, failure.code)
        ? ""
        : copy.sessionSafeUnknown;
  // One visible action per state: a failure keeps only its composed card
  // action plus the valid lifecycle retry; idle and ready keep their single
  // primary. Command failures surface a "Try again" in place of the row.
  const operationRetry = failure !== null && failure.code === "operation";
  const failureVisible = failure !== null;
  const primaryKeys: Record<string, boolean> = {
    start: !failureVisible,
    restart: !failureVisible && status.phase === "ready" && opened,
    stop: !failureVisible && status.phase === "ready" && opened,
    cancel: false,
  };
  for (const key of ["start", "restart", "stop", "cancel"] as const) {
    const allowed = failureVisible
      ? // The composed card action plus a plain lifecycle retry when valid.
        (key === "start" && enabled.start) ||
        ((key === "restart" || key === "stop") && enabled[key])
      : primaryKeys[key];
    element<HTMLButtonElement>(key).hidden = !opened || !allowed;
    element<HTMLButtonElement>(key).disabled = pending && key !== "cancel";
  }
  const retry = element<HTMLButtonElement>("retry");
  retry.hidden = !operationRetry;
  retry.disabled = pending;
  element("updates-summary").textContent = updateText(status.update);
  element<HTMLButtonElement>("check").disabled =
    pending || enabled.busy || status.phase !== "ready";
  element<HTMLButtonElement>("native-update").disabled =
    pending || enabled.busy;
  element<HTMLInputElement>("background").checked = status.background;
  element<HTMLInputElement>("background").disabled = pending || enabled.busy;
  renderSteps();
  const startupNow = startupUnderway();
  renderProgress(startupNow);
  // During an active startup the checklist summary folds into completed-step
  // count text; the technical rows stay one disclosure deeper. An explicit
  // user expansion (keepOpen) survives every re-render.
  const doneCount = (status.steps ?? []).filter(
    (entry) => entry.state === "done",
  ).length;
  element("startup-details-summary").textContent = startupNow
    ? `${copy.startupDetails} · ${copy.stepsCompleted(doneCount)}`
    : copy.startupDetails;
  element("panel-sandbox").setAttribute("aria-busy", String(view.busy));
  renderPolicy();
  renderMount();
  const errorShown = !element("error").hidden;
  if (errorWasHidden && errorShown) focusAlert();
  errorWasHidden = !errorShown;
}
let errorWasHidden = true;
function focusAlert() {
  // Move programmatic focus to the failure heading once the alert appears.
  const heading = element("phase");
  heading.tabIndex = -1;
  heading.focus();
}
async function refresh() {
  try {
    const previousPhase = status.phase;
    status = await invoke<Status>("status");
    opened = true;
    render();
    if (previousPhase !== "ready" && status.phase === "ready") void loadMount();
  } catch {
    status.failure = { code: "controller", message: copy.connectionError };
    opened = true;
    render();
  }
}
async function command(
  name: string,
  args?: Record<string, unknown>,
  errorId?: string,
) {
  operationFailure = null;
  pending = true;
  render();
  try {
    await invoke(name, args);
  } catch (error) {
    const message =
      typeof error === "object" &&
      error !== null &&
      "message" in error &&
      typeof error.message === "string"
        ? error.message
        : copy.connectionError;
    operationFailure = { code: "operation", message };
    if (errorId) {
      element(errorId).textContent = message;
      element(errorId).hidden = false;
    }
    render();
    return false;
  } finally {
    pending = false;
    await refresh();
    if (name === "start" || name === "restart") void loadMount();
  }
  return true;
}
for (const [id, name] of [
  ["start", "start"],
  ["restart", "restart"],
  ["stop", "stop"],
  ["cancel", "cancel"],
  ["check", "check_updates"],
  ["native-update", "native_update"],
] as const)
  element(id).addEventListener("click", () => void command(name));
// A command failed; "Try again" re-runs the lifecycle start in place.
element("retry").addEventListener("click", () => void command("start"));
// The one-click remediation button is derived from the current failure;
// only the three first-run runtime conditions map to a recovery action.
element("recover").addEventListener("click", () => {
  const failure = status.failure ?? operationFailure;
  const action = failure === null ? null : recoveryAction(failure);
  if (action) void command("recover_runtime", { kind: action.kind });
});
element<HTMLInputElement>("background").addEventListener(
  "change",
  () =>
    void command("set_background", {
      enabled: element<HTMLInputElement>("background").checked,
    }),
);

// Tabs
const tabs = [
  ["tab-sandbox", "panel-sandbox"],
  ["tab-settings", "panel-settings"],
] as const;
function selectTab(tab: (typeof tabs)[number][0]) {
  for (const [tabId, panelId] of tabs) {
    const active = tabId === tab;
    const button = element(tabId);
    button.setAttribute("aria-selected", String(active));
    button.tabIndex = active ? 0 : -1;
    button.classList.toggle("active", active);
    element(panelId).hidden = !active;
  }
}
for (const [tabId] of tabs)
  element(tabId).addEventListener("click", () => selectTab(tabId));
// Conventional tab keyboard behavior: Left/Right and Home/End move focus and
// selection; the unselected tab leaves the tab sequence.
function tabKeyNavigation(index: number) {
  return (event: KeyboardEvent) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const target =
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? tabs.length - 1
          : (index + (event.key === "ArrowRight" ? 1 : tabs.length - 1)) %
            tabs.length;
    selectTab(tabs[target][0]);
    element(tabs[target][0]).focus();
  };
}
tabs.forEach(([tabId], index) => {
  element(tabId).addEventListener("keydown", tabKeyNavigation(index));
});
// Remember explicit checklist expansions so re-renders never fold them back.
for (const id of ["startup-details"] as const) {
  element(id).addEventListener("toggle", () => {
    element<HTMLDetailsElement>(id).dataset.keepOpen = String(
      element<HTMLDetailsElement>(id).open,
    );
  });
}
selectTab("tab-sandbox");

// Logs: the native feed is redacted; the view only renders inert text.
const LOG_NODE_LIMIT = 1000;
// One-line tolerance so small scroll offsets still count as "at the bottom".
const FOLLOW_TOLERANCE = 24;
let logsPaused = false;
let logsFollow = true;
function atLogBottom(): boolean {
  const list = element("log-list");
  return (
    list.scrollHeight - list.scrollTop - list.clientHeight <= FOLLOW_TOLERANCE
  );
}
function appendLogs(entries: LogEntry[]) {
  const list = element("log-list");
  // Real output replaces the placeholder as soon as it arrives.
  list.querySelector(".policy-note")?.remove();
  const follow = logsFollow || atLogBottom();
  for (const entry of entries) {
    const line = document.createElement("div");
    line.className = "log-line";
    const source = document.createElement("span");
    source.className = "log-source";
    source.textContent = entry.source;
    line.append(source);
    line.append(document.createTextNode(` ${entry.line}`));
    list.append(line);
  }
  while (list.childElementCount > LOG_NODE_LIMIT)
    list.firstElementChild?.remove();
  // Reading an earlier line is preserved; following only continues from the
  // bottom, and paused readers are told messages arrived.
  if (follow) list.scrollTop = list.scrollHeight;
  else element("logs-status").textContent = copy.logsNewMessages;
}
element("logs-pause").textContent = copy.logsPause;
element("logs-pause").addEventListener("click", () => {
  logsPaused = !logsPaused;
  element("logs-pause").textContent = logsPaused
    ? copy.logsResume
    : copy.logsPause;
  element("logs-pause").setAttribute("aria-pressed", String(logsPaused));
  if (!logsPaused) element("logs-status").textContent = "";
});
// Follow the newest line only while the reader stays at the bottom.
element("log-list").addEventListener("scroll", () => {
  const bottom = atLogBottom();
  if (bottom) {
    logsFollow = true;
    element("logs-status").textContent = "";
  } else logsFollow = false;
});
element("logs-clear").addEventListener("click", () => {
  logsFollow = true;
  logsPaused = false;
  element("logs-pause").textContent = copy.logsPause;
  element("logs-pause").setAttribute("aria-pressed", "false");
  element("logs-status").textContent = "";
  element("log-list").replaceChildren();
});
// Diagnostics copy stays in the technical section and uses the same
// redacted source the UI renders; the controller redacts before delivery.
element("logs-copy").addEventListener("click", async () => {
  const lines = [...element("log-list").children]
    .map((node) => node.textContent?.trim() ?? "")
    .filter((text) => text.length > 0);
  const text = lines.join("\n");
  const statusNode = element("logs-status");
  try {
    await navigator.clipboard.writeText(text);
    statusNode.textContent = copy.logsCopied;
  } catch {
    statusNode.textContent = text;
  }
});
function showLogsEmpty() {
  const list = element("log-list");
  if (list.childElementCount) return;
  const empty = document.createElement("p");
  empty.className = "policy-note";
  empty.textContent = copy.logsEmpty;
  list.append(empty);
}
showLogsEmpty();
const logPoll = window.setInterval(async () => {
  if (logsPaused) return;
  try {
    const entries = await invoke<LogEntry[]>("take_logs");
    if (entries.length) appendLogs(entries);
    else if (!element("log-list").querySelector(".log-line")) showLogsEmpty();
  } catch {
    // The controller may be unavailable; the next poll retries.
  }
}, 1500);
window.addEventListener("pagehide", () => window.clearInterval(logPoll), {
  once: true,
});

// Data mount
let appliedMount: string | null = null;
let configuredMount: string | null = null;
let configuredNamedMounts: NamedMount[] = [];
let appliedNamedMounts: NamedMount[] = [];
let namedMountAvailable = false;
let renderedMountRows = "";
let mountSupported: boolean | null = null;
let mountLoadFailed = false;
const mountDrafts = new Map<string, string>();
let newMountName = "";
const mountIcons = {
  folder:
    '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 6h7l2 2h9v10H3z"/></svg>',
  mount:
    '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v12m-4-4 4 4 4-4M4 17v3h16v-3"/></svg>',
  unmount:
    '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 16V4M8 8l4-4 4 4M4 17v3h16v-3"/></svg>',
  restart:
    '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 7v5h-5M20 12a8 8 0 1 0-2 5"/></svg>',
};
type MountIcon = keyof typeof mountIcons;
function setMountIcon(
  button: HTMLButtonElement,
  icon: MountIcon,
  label: string,
) {
  button.className = "mount-icon";
  button.innerHTML = mountIcons[icon];
  button.title = label;
  button.setAttribute("aria-label", label);
}
setMountIcon(
  element<HTMLButtonElement>("mount-restart"),
  "restart",
  copy.dataMountRestart,
);
function namedMountsNeedRestart() {
  return (
    configuredNamedMounts.length !== appliedNamedMounts.length ||
    configuredNamedMounts.some(
      (mount, index) =>
        mount.name !== appliedNamedMounts[index]?.name ||
        mount.path !== appliedNamedMounts[index]?.path,
    )
  );
}
function mountNeedsRestart() {
  return configuredMount !== appliedMount || namedMountsNeedRestart();
}
function renderMount() {
  const view = dataMountView(configuredMount, appliedMount, status);
  const list = el<"tbody">("mount-list");
  const ready =
    status.phase === "ready" && status.failure?.code !== "controller";
  const names = new Set(configuredNamedMounts.map((mount) => mount.name));
  if (ready && mountSupported === true)
    for (const mount of appliedNamedMounts) names.add(mount.name);
  const mappings = [
    {
      target: "/data",
      name: undefined,
      configured: configuredMount,
      applied: appliedMount,
    },
    ...[...names].map((name) => ({
      target: `/mnt/${name}`,
      name,
      configured:
        configuredNamedMounts.find((mount) => mount.name === name)?.path ??
        null,
      applied:
        appliedNamedMounts.find((mount) => mount.name === name)?.path ?? null,
    })),
  ];
  const rowKey = JSON.stringify([
    mappings,
    ready,
    mountSupported,
    namedMountAvailable,
  ]);
  if (renderedMountRows !== rowKey) {
    const focused =
      document.activeElement instanceof HTMLInputElement
        ? document.activeElement
        : null;
    const focusKey = focused?.dataset.mountFocus;
    const selection = focused
      ? ([focused.selectionStart, focused.selectionEnd] as const)
      : null;
    renderedMountRows = rowKey;
    list.replaceChildren();
    for (const mapping of mappings) {
      const row = list.insertRow();
      row.insertCell().textContent = mapping.target;
      const input = mountPathInput(
        row.insertCell(),
        mapping.target,
        mapping.configured,
      );
      const state = mountRowState(mapping.configured, mapping.applied, status);
      const stateCell = row.insertCell();
      const addDetail = (text: string) => {
        const detail = document.createElement("span");
        detail.className = "mount-active-path";
        detail.textContent = text;
        stateCell.append(detail);
      };
      const updateState = () => {
        const unsaved = input.value.trim() !== (mapping.configured ?? "");
        stateCell.textContent = unsaved
          ? copy.mountUnsaved
          : mountSupported === false && mapping.configured
            ? copy.dataMountUnavailableSaved
            : state.state;
        if (unsaved && mapping.configured)
          addDetail(copy.mountSavedPath(mapping.configured));
        const activePath =
          unsaved && ready ? mapping.applied : state.activePath;
        if (activePath) addDetail(copy.mountCurrentPath(activePath));
      };
      input.addEventListener("input", updateState);
      updateState();
      const mount = mountButton(
        "mount",
        copy.mountActionLabel(mapping.target),
        () => saveMount(mapping.target, mapping.name, input),
      );
      row.insertCell().append(mount);
      const unmount = mountButton(
        "unmount",
        copy.unmountActionLabel(mapping.target),
        () => removeMount(mapping.target, mapping.name),
      );
      unmount.dataset.available = String(Boolean(mapping.configured));
      unmount.dataset.allowUnsupported = "true";
      row.insertCell().append(unmount);
    }
    if (mountSupported === true && namedMountAvailable) {
      const row = list.insertRow();
      const nameCell = row.insertCell();
      nameCell.className = "mount-name-cell";
      nameCell.append("/mnt/");
      const nameInput = document.createElement("input");
      nameInput.placeholder = copy.namedMountNamePlaceholder;
      nameInput.setAttribute("aria-label", copy.mountNewName);
      nameInput.dataset.mountFocus = "new-name";
      nameInput.value = newMountName;
      nameInput.addEventListener("input", () => {
        newMountName = nameInput.value;
      });
      nameCell.append(nameInput);
      const pathInput = mountPathInput(row.insertCell(), "new", null);
      const stateCell = row.insertCell();
      const updateState = () => {
        stateCell.textContent =
          nameInput.value || pathInput.value
            ? copy.mountUnsaved
            : copy.mountNotMapped;
      };
      nameInput.addEventListener("input", updateState);
      pathInput.addEventListener("input", updateState);
      updateState();
      row.insertCell().append(
        mountButton("mount", copy.mountNewAction, () => {
          const name = nameInput.value.trim();
          if (!validMountName(name)) {
            showMountError(copy.namedMountInvalid, nameInput);
            return;
          }
          if (names.has(name)) {
            showMountError(copy.mountNameExists, nameInput);
            return;
          }
          saveMount("new", name, pathInput);
        }),
      );
      row.insertCell().append(
        mountButton("unmount", copy.mountNewClear, () => {
          newMountName = "";
          mountDrafts.delete("new");
          nameInput.value = "";
          pathInput.value = "";
          updateState();
          element("mount-error").hidden = true;
        }),
      );
    }
    if (focusKey) {
      const replacement = [...list.querySelectorAll("input")].find(
        (input) => input.dataset.mountFocus === focusKey,
      );
      replacement?.focus();
      if (
        replacement &&
        selection?.[0] !== null &&
        selection?.[1] !== null &&
        selection
      )
        replacement.setSelectionRange(selection[0], selection[1]);
    }
  }
  for (const control of list.querySelectorAll("button, input")) {
    if (
      control instanceof HTMLButtonElement ||
      control instanceof HTMLInputElement
    )
      control.disabled =
        pending ||
        control.dataset.available === "false" ||
        (mountSupported !== true &&
          control.dataset.allowUnsupported !== "true");
  }
  element<HTMLTableElement>("mount-table").hidden = mountSupported === null;
  element("data-mount-intro").textContent = mountLoadFailed
    ? copy.dataMountIntro
    : mountSupported === null
      ? copy.dataMountChecking
      : mountSupported
        ? copy.dataMountIntro
        : copy.dataMountUnavailableIntro;
  element("mount-current").textContent = mountLoadFailed
    ? copy.dataMountLoadFailed
    : mountSupported === null
      ? copy.dataMountChecking
      : mountSupported
        ? mountNeedsRestart() &&
          status.phase === "ready" &&
          status.failure?.code !== "controller"
          ? configuredMount === null &&
            appliedMount !== null &&
            !namedMountsNeedRestart()
            ? view.notice
            : copy.dataMountPending
          : view.notice
        : copy.dataMountUnavailableNone;
  element("named-mount-unavailable").hidden =
    mountSupported !== true || namedMountAvailable;
  const restartRequired =
    mountSupported === true &&
    mountNeedsRestart() &&
    status.phase === "ready" &&
    status.failure?.code !== "controller";
  element("mount-restart-row").dataset.pending = String(restartRequired);
  element<HTMLButtonElement>("mount-restart").hidden = !restartRequired;
  element<HTMLButtonElement>("mount-restart").disabled = pending;
}
function mountButton(
  icon: MountIcon,
  label: string,
  action: () => void,
): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  setMountIcon(button, icon, label);
  button.addEventListener("click", action);
  return button;
}
function mountPathInput(
  cell: HTMLTableCellElement,
  target: string,
  configured: string | null,
): HTMLInputElement {
  const wrapper = document.createElement("div");
  wrapper.className = "mount-path";
  const input = document.createElement("input");
  input.type = "text";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.placeholder = copy.dataMountPlaceholder;
  input.setAttribute(
    "aria-label",
    target === "new" ? copy.mountNewPath : copy.mountLocalLabel(target),
  );
  input.dataset.mountFocus = target;
  input.value = mountDrafts.get(target) ?? configured ?? "";
  input.addEventListener("input", () => mountDrafts.set(target, input.value));
  const choose = mountButton(
    "folder",
    target === "new" ? copy.mountNewChoose : copy.mountChooseLabel(target),
    () => {
      void chooseMountFolder(target, input, configured);
    },
  );
  wrapper.append(input, choose);
  cell.append(wrapper);
  return input;
}
function showMountError(message: string, input: HTMLInputElement) {
  const error = element("mount-error");
  error.textContent = message;
  error.hidden = false;
  input.focus();
}
async function chooseMountFolder(
  target: string,
  input: HTMLInputElement,
  configured: string | null,
) {
  const error = element("mount-error");
  error.hidden = true;
  try {
    const path = await open({
      directory: true,
      multiple: false,
      title:
        target === "/data"
          ? copy.dataMountChooseTitle
          : copy.namedMountChooseTitle,
      defaultPath: configured ?? undefined,
    });
    if (typeof path === "string") {
      mountDrafts.set(target, path);
      const current =
        [...element("mount-list").querySelectorAll("input")].find(
          (item) => item.dataset.mountFocus === target,
        ) ?? input;
      current.value = path;
      current.dispatchEvent(new Event("input", { bubbles: true }));
      current.focus();
    }
  } catch {
    error.hidden = false;
    error.textContent = copy.dataMountChooseFailed;
  }
}
function saveMount(
  target: string,
  name: string | undefined,
  input: HTMLInputElement,
) {
  const path = input.value.trim();
  if (!absoluteFolderPath(path)) {
    showMountError(copy.dataMountInvalid, input);
    return;
  }
  element("mount-error").hidden = true;
  const payload = name === undefined ? { path } : { name, path };
  void command("set_data_mount", { input: payload }, "mount-error").then(
    (saved) => {
      if (saved) {
        mountDrafts.delete(target);
        if (target === "new") newMountName = "";
        void loadMount();
      }
    },
  );
}
function removeMount(target: string, name: string | undefined) {
  element("mount-error").hidden = true;
  const payload = name === undefined ? { path: null } : { name, path: null };
  void command("set_data_mount", { input: payload }, "mount-error").then(
    (saved) => {
      if (saved) {
        mountDrafts.delete(target);
        void loadMount();
      }
    },
  );
}
async function loadMount() {
  try {
    const state = await invoke<{
      path: string | null;
      applied_path: string | null;
      supported: boolean;
      named_mounts?: NamedMount[];
      applied_named_mounts?: NamedMount[];
    }>("get_data_mount");
    if (
      (state.named_mounts === undefined) !==
      (state.applied_named_mounts === undefined)
    )
      throw new Error("Incomplete host-folder settings");
    configuredMount = state.path;
    appliedMount = state.applied_path;
    mountSupported = state.supported;
    namedMountAvailable = state.named_mounts !== undefined;
    configuredNamedMounts = state.named_mounts ?? [];
    appliedNamedMounts = state.applied_named_mounts ?? [];
    mountLoadFailed = false;
  } catch {
    mountSupported = null;
    mountLoadFailed = true;
  }
  renderMount();
}
element("mount-section").addEventListener("toggle", () => {
  if (element<HTMLDetailsElement>("mount-section").open && mountLoadFailed)
    void loadMount();
});
element("mount-restart").addEventListener("click", () => {
  void command("restart").then((restarted) => {
    if (restarted) void loadMount();
  });
});

element("add-block").addEventListener("click", () => {
  const input = element<HTMLInputElement>("block-input");
  if (!validBlock(input.value)) {
    entryWarning = true;
    policyInvalid();
    input.focus();
    return;
  }
  entryWarning = false;
  policy.additionalBlocks.push(input.value.trim());
  policyDirty = true;
  input.value = "";
  renderBlocks();
  renderPolicy();
});
/** Validate a form triple and return the entry, or null when rejected. The
 * private channel uses host-* ids with a plain label-input; the shared
 * channel prefixes every field with cgnat-. */
function endpointForm(cgnat: boolean): {
  endpoint: PolicyDraft["allowedEndpoints"][number];
  inputs: HTMLInputElement[];
} | null {
  const addressId = cgnat ? "cgnat-input" : "host-input";
  const portsId = cgnat ? "cgnat-ports" : "host-ports";
  const labelId = cgnat ? "cgnat-label-input" : "label-input";
  const protocolId = cgnat ? "cgnat-protocol" : "host-protocol";
  const address = element<HTMLInputElement>(addressId).value;
  const protocol = element<HTMLSelectElement>(protocolId)
    .value as EndpointProtocol;
  const portsText = element<HTMLInputElement>(portsId).value;
  if (!validEndpoint(address, protocol, portsText, cgnat)) {
    // Surface the rejection inline; the native controller validates the same
    // authoritatively, so a silent return here reads as a lost entry.
    entryWarning = true;
    policyInvalid();
    element<HTMLInputElement>(addressId).focus();
    return null;
  }
  return {
    endpoint: {
      address: address.trim(),
      protocol,
      ports: parsePorts(portsText) ?? [],
      label: element<HTMLInputElement>(labelId).value.trim(),
    },
    inputs: [
      element<HTMLInputElement>(addressId),
      element<HTMLInputElement>(portsId),
      element<HTMLInputElement>(labelId),
    ],
  };
}
element("add-host").addEventListener("click", () => {
  const form = endpointForm(false);
  if (!form) return;
  entryWarning = false;
  policy.allowedEndpoints.push(form.endpoint);
  policyDirty = true;
  for (const input of form.inputs) input.value = "";
  renderHosts();
  renderPolicy();
});
element("add-cgnat").addEventListener("click", () => {
  const form = endpointForm(true);
  if (!form) return;
  entryWarning = false;
  policy.cgnatEndpoints.push(form.endpoint);
  policyDirty = true;
  for (const input of form.inputs) input.value = "";
  renderCgnatHosts();
  renderPolicy();
});
function toViewEndpoint(
  endpoint: PolicyDraft["allowedEndpoints"][number],
): PolicyViewEndpoint {
  return {
    address: endpoint.address,
    protocol: endpoint.protocol,
    ports: [...endpoint.ports],
    label: endpoint.label ? endpoint.label : null,
  };
}
function toDraftEndpoint(
  endpoint: PolicyViewEndpoint,
): PolicyDraft["allowedEndpoints"][number] {
  return {
    address: endpoint.address,
    protocol: endpoint.protocol === "UDP" ? "UDP" : "TCP",
    ports: [...endpoint.ports],
    label: endpoint.label ?? "",
  };
}
async function loadPolicy() {
  try {
    const view = await invoke<PolicyView>("get_network_policy");
    renderProtected(view.protected);
    pendingExceptions = (view.pendingExceptions ?? []).map((entry) => ({
      ...entry,
      label: entry.label ?? null,
    }));
    renderPending();
    if (!policyDirty) {
      policy = {
        additionalBlocks: [...view.additionalBlocks],
        allowedEndpoints: view.allowedEndpoints.map(toDraftEndpoint),
        cgnatEndpoints: view.cgnatEndpoints.map(toDraftEndpoint),
      };
      renderBlocks();
      renderHosts();
      renderCgnatHosts();
    }
    renderPolicy();
  } catch {
    // The policy list is optional context; native errors stay authoritative.
  }
}
element("save-policy").addEventListener("click", () => {
  if (policyInvalid()) return;
  void command("set_network_policy", {
    policy: {
      additionalBlocks: [...policy.additionalBlocks],
      allowedEndpoints: policy.allowedEndpoints.map(toViewEndpoint),
      cgnatEndpoints: policy.cgnatEndpoints.map(toViewEndpoint),
    },
  }).then((saved) => {
    // Keep the draft dirty when the native controller rejected the policy so
    // a later reload cannot silently drop the unsaved entries.
    if (saved) policyDirty = false;
  });
});
element("reset-policy").addEventListener("click", () => {
  policy = structuredClone(defaultPolicy);
  policyDirty = true;
  renderBlocks();
  renderHosts();
  renderCgnatHosts();
  renderPolicy();
});
for (const id of [
  "block-input",
  "host-input",
  "host-ports",
  "cgnat-input",
  "cgnat-ports",
] as const)
  element(id).addEventListener("input", () => {
    entryWarning = false;
    renderPolicy();
  });
render();
void loadPolicy();
void loadMount();
// The neutral opening state stays until the first status lands; a first-run
// idle sandbox then starts automatically exactly as before.
void refresh().then(() => {
  if (opened && status.phase === "idle" && status.failure === null)
    void command("start");
});
const poll = window.setInterval(() => void refresh(), 1000);
window.addEventListener("pagehide", () => clearInterval(poll), { once: true });
