import { invoke } from "@tauri-apps/api/core";
import { copy } from "./copy";
import {
  actions,
  defaultPolicy,
  type EndpointProtocol,
  isCgnat,
  recoveryAction,
  type LogEntry,
  type PolicyDraft,
  parsePorts,
  type Status,
  updateText,
  validBlock,
  validEndpoint,
} from "./model";
import "./style.css";

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing startup root");
root.innerHTML = `<section class="setup">
<p class="eyebrow" id="eyebrow"></p><h1 id="title"></h1><p class="subtitle" id="subtitle"></p>
<nav class="tabs" role="tablist" aria-label="Setup sections">
<button id="tab-sandbox" role="tab" type="button"></button>
<button id="tab-settings" role="tab" type="button"></button>
</nav>
<div id="panel-sandbox" role="tabpanel">
<div class="notice"><span class="indicator" aria-hidden="true"></span><div><h2 id="phase" aria-live="polite"></h2><p id="release"></p></div></div>
<p id="error" role="alert" hidden></p><button id="recover" type="button" hidden></button>
<ol class="steps" id="steps"></ol>
<div class="actions"><button id="start" type="button"></button><button id="restart" type="button"></button><button id="stop" type="button"></button><button id="cancel" type="button"></button></div>
<hr>
<p id="updates" aria-live="polite"></p>
<div class="actions"><button id="check" type="button"></button><button id="native-update" type="button"></button></div>
<hr>
<h2 id="logs-title"></h2>
<div class="actions log-actions"><button id="logs-pause" type="button"></button><button id="logs-clear" type="button"></button></div>
<div class="log-list" id="log-list" role="log" aria-live="off" tabindex="0"></div>
<p class="policy-note" id="minimized-hint"></p>
</div>
<div id="panel-settings" role="tabpanel" hidden>
<label class="background"><input id="background" type="checkbox"><span id="background-copy"></span></label>
<hr>
<section class="policy" aria-labelledby="policy-title">
<h2 id="policy-title"></h2>
<p class="policy-intro" id="policy-intro"></p>
<h3 id="protected-title"></h3>
<ul class="policy-list" id="protected-list"></ul>
<p class="policy-note" id="protected-note"></p>
<label class="policy-label" for="block-input" id="blocks-label"></label>
<ul class="policy-list" id="blocks-list"></ul>
<div class="policy-row"><input id="block-input" type="text" autocomplete="off"><button id="add-block" type="button"></button></div>
<h3 id="hosts-label"></h3>
<p class="policy-note" id="hosts-intro"></p>
<ul class="policy-list" id="hosts-list"></ul>
<div class="policy-row"><input id="host-input" type="text" autocomplete="off"><select id="host-protocol"><option value="TCP">TCP</option><option value="UDP">UDP</option></select><input id="host-ports" type="text" autocomplete="off"><input id="label-input" type="text" autocomplete="off"><button id="add-host" type="button"></button></div>
<h3 id="cgnat-label"></h3>
<p class="policy-note" id="cgnat-intro"></p>
<ul class="policy-list" id="cgnat-list"></ul>
<p class="policy-warning" id="cgnat-warning"></p>
<div class="policy-row"><input id="cgnat-input" type="text" autocomplete="off"><select id="cgnat-protocol"><option value="TCP">TCP</option><option value="UDP">UDP</option></select><input id="cgnat-ports" type="text" autocomplete="off"><input id="cgnat-label-input" type="text" autocomplete="off"><button id="add-cgnat" type="button"></button></div>
<h3 id="pending-label" hidden></h3>
<p class="policy-note" id="pending-intro" hidden></p>
<ul class="policy-list" id="pending-list" hidden></ul>
<p class="policy-warning" id="allowlist-warning"></p>
<p id="policy-error" role="alert" hidden></p>
<p class="policy-note" id="restart-required" role="status" hidden></p>
<div class="actions"><button id="save-policy" type="button"></button><button id="reset-policy" type="button"></button></div>
</section>
<hr>
<section class="policy" aria-labelledby="data-mount-title">
<h2 id="data-mount-title"></h2>
<p class="policy-intro" id="data-mount-intro"></p>
<p class="policy-note" id="mount-current"></p>
<div class="policy-row"><input id="mount-input" type="text" autocomplete="off" spellcheck="false"><button id="mount-add" type="button"></button><button id="mount-clear" type="button"></button></div>
<p id="mount-error" role="alert" hidden></p>
</section>
</div>
</section>`;
function element<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing setup element ${id}`);
  return node as T;
}
element("title").textContent = copy.title;
element("eyebrow").textContent = copy.eyebrow;
element("subtitle").textContent = copy.subtitle;
element("background-copy").textContent = copy.background;
for (const key of ["start", "restart", "stop", "cancel"] as const)
  element(key).textContent = copy[key];
element("check").textContent = copy.updates;
element("native-update").textContent = copy.nativeUpdate;
element("policy-title").textContent = copy.networkIsolation;
element("policy-intro").textContent = copy.networkIsolationIntro;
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
element("pending-label").textContent = copy.pendingMigration;
element("pending-intro").textContent = copy.pendingMigrationIntro;
element("allowlist-warning").textContent = copy.allowlistWarning;
element("restart-required").textContent = copy.restartRequired;
element("save-policy").textContent = copy.savePolicy;
element("reset-policy").textContent = copy.resetPolicy;
element("tab-sandbox").textContent = copy.tabSandbox;
element("tab-settings").textContent = copy.tabSettings;
element("logs-title").textContent = copy.logs;
element("logs-clear").textContent = copy.logsClear;
element("minimized-hint").textContent = copy.minimizedHint;
element("data-mount-title").textContent = copy.dataMount;
element("data-mount-intro").textContent = copy.dataMountIntro;
element("mount-add").textContent = copy.dataMountAdd;
element("mount-clear").textContent = copy.dataMountClear;
element<HTMLInputElement>("mount-input").placeholder =
  copy.dataMountPlaceholder;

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
function renderList(
  id: string,
  rows: { text: string; secondary?: string; removable?: () => void }[],
  removeLabel: string,
) {
  const list = element(id);
  list.replaceChildren();
  for (const row of rows) {
    const item = document.createElement("li");
    item.textContent = row.text;
    if (row.secondary !== undefined) {
      const note = document.createElement("span");
      note.className = "policy-secondary";
      item.append(" ", note);
      note.textContent = row.secondary;
    }
    if (row.removable) {
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "policy-remove";
      remove.textContent = removeLabel;
      remove.addEventListener("click", row.removable);
      item.append(remove);
    }
    list.append(item);
  }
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
  renderList(
    "blocks-list",
    policy.additionalBlocks.map((block, index) => ({
      text: block,
      removable: () => {
        policy.additionalBlocks.splice(index, 1);
        policyDirty = true;
        renderBlocks();
        renderPolicy();
      },
    })),
    copy.remove,
  );
}
function endpointText(endpoint: {
  address: string;
  protocol: EndpointProtocol;
  ports: number[];
}): string {
  return `${endpoint.address} · ${endpoint.protocol} ${endpoint.ports.join(", ")}`;
}
function renderHosts() {
  renderList(
    "hosts-list",
    policy.allowedEndpoints.map((endpoint, index) => ({
      text: endpointText(endpoint),
      secondary: endpoint.label,
      removable: () => {
        policy.allowedEndpoints.splice(index, 1);
        policyDirty = true;
        renderHosts();
        renderPolicy();
      },
    })),
    copy.remove,
  );
}
function renderCgnatHosts() {
  renderList(
    "cgnat-list",
    policy.cgnatEndpoints.map((endpoint, index) => ({
      text: endpointText(endpoint),
      secondary: endpoint.label,
      removable: () => {
        policy.cgnatEndpoints.splice(index, 1);
        policyDirty = true;
        renderCgnatHosts();
        renderPolicy();
      },
    })),
    copy.remove,
  );
}
/** Legacy IP-only entries stay listed but disabled until re-entered as
 * endpoints; there is no automatic conversion. "Convert" only pre-fills the
 * endpoint form with a suggested TCP 443 port; the user confirms explicitly. */
function renderPending() {
  const list = element("pending-list");
  list.replaceChildren();
  for (const entry of pendingExceptions) {
    const item = document.createElement("li");
    item.textContent = entry.unnecessary
      ? `${entry.address} — ${copy.pendingUnnecessary}`
      : entry.address;
    if (entry.label) {
      const note = document.createElement("span");
      note.className = "policy-secondary";
      item.append(" ", note);
      note.textContent = entry.label;
    }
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
      item.append(" ", promote);
    }
    list.append(item);
  }
  const visible = pendingExceptions.length > 0;
  list.hidden = !visible;
  element("pending-label").hidden = !visible;
  element("pending-intro").hidden = !visible;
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
function render() {
  const enabled = actions(status);
  element("phase").textContent = copy.phases[status.phase];
  element("release").textContent = status.release ?? "";
  const failure = status.failure ?? operationFailure;
  element("error").hidden = failure === null;
  element("error").textContent = failure?.message ?? "";
  const recovery = failure === null ? null : recoveryAction(failure);
  const recover = element<HTMLButtonElement>("recover");
  recover.hidden = recovery === null;
  recover.textContent = recovery?.label ?? "";
  recover.disabled = pending;
  element("updates").textContent = updateText(status.update);
  for (const key of ["start", "restart", "stop", "cancel"] as const) {
    element<HTMLButtonElement>(key).hidden = !enabled[key];
    element<HTMLButtonElement>(key).disabled = pending && key !== "cancel";
  }
  element<HTMLButtonElement>("check").disabled =
    pending || enabled.busy || status.phase !== "ready";
  element<HTMLButtonElement>("native-update").disabled =
    pending || enabled.busy;
  element<HTMLInputElement>("background").checked = status.background;
  element<HTMLInputElement>("background").disabled = pending || enabled.busy;
  renderSteps();
  renderPolicy();
}
async function refresh() {
  try {
    status = await invoke<Status>("status");
    render();
  } catch {
    status.failure = { code: "controller", message: copy.connectionError };
    render();
  }
}
async function command(name: string, args?: Record<string, unknown>) {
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
    render();
    return false;
  } finally {
    pending = false;
    await refresh();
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
])
  element(id).addEventListener("click", () => void command(name));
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
    button.classList.toggle("active", active);
    element(panelId).hidden = !active;
  }
}
for (const [tabId] of tabs)
  element(tabId).addEventListener("click", () => selectTab(tabId));
selectTab("tab-sandbox");

// Logs: the native feed is redacted; the view only renders inert text.
const LOG_NODE_LIMIT = 1000;
let logsPaused = false;
function appendLogs(entries: LogEntry[]) {
  const list = element("log-list");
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
  list.scrollTop = list.scrollHeight;
}
element("logs-pause").textContent = copy.logsPause;
element("logs-pause").addEventListener("click", () => {
  logsPaused = !logsPaused;
  element("logs-pause").textContent = logsPaused
    ? copy.logsResume
    : copy.logsPause;
  element("logs-pause").setAttribute("aria-pressed", String(logsPaused));
});
element("logs-clear").addEventListener("click", () =>
  element("log-list").replaceChildren(),
);
const logPoll = window.setInterval(async () => {
  if (logsPaused) return;
  try {
    const entries = await invoke<LogEntry[]>("take_logs");
    if (entries.length) appendLogs(entries);
    else if (!element("log-list").childElementCount) {
      const empty = document.createElement("p");
      empty.className = "policy-note";
      empty.textContent = copy.logsEmpty;
      element("log-list").append(empty);
    }
  } catch {
    // The controller may be unavailable; the next poll retries.
  }
}, 1500);
window.addEventListener("pagehide", () => window.clearInterval(logPoll), {
  once: true,
});

// Data mount
let appliedMount: string | null = null;
function renderMount() {
  element("mount-current").textContent = appliedMount
    ? `${copy.dataMountApplied} ${appliedMount}${
        status.restart_required ? ` ${copy.dataMountPending}` : ""
      }`
    : copy.dataMountNone;
  element<HTMLButtonElement>("mount-clear").disabled = pending || !appliedMount;
  element<HTMLInputElement>("mount-input").disabled = pending;
  element<HTMLButtonElement>("mount-add").disabled = pending;
}
async function loadMount() {
  try {
    appliedMount = await invoke<string | null>("get_data_mount");
  } catch {
    appliedMount = null;
  }
  renderMount();
}
element("mount-clear").addEventListener("click", () => {
  void command("set_data_mount", { input: { path: null } }).then((saved) => {
    if (saved) void loadMount();
  });
});
element("mount-add").addEventListener("click", () => {
  const input = element<HTMLInputElement>("mount-input");
  const path = input.value.trim();
  const error = element("mount-error");
  if (!path.startsWith("/")) {
    error.hidden = false;
    error.textContent = copy.dataMountInvalid;
    input.focus();
    return;
  }
  error.hidden = true;
  void command("set_data_mount", { input: { path } }).then((saved) => {
    if (saved) {
      input.value = "";
      void loadMount();
    }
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
void refresh().then(() => {
  if (status.phase === "idle" && status.failure === null) void command("start");
});
const poll = setInterval(() => void refresh(), 1000);
window.addEventListener("pagehide", () => clearInterval(poll), { once: true });
