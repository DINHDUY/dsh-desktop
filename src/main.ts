import { invoke } from "@tauri-apps/api/core";
import { copy } from "./copy";
import {
  actions,
  defaultPolicy,
  type PolicyDraft,
  type Status,
  updateText,
  validBlock,
  validHost,
} from "./model";
import "./style.css";

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing startup root");
root.innerHTML = `<section class="setup"><p class="eyebrow" id="eyebrow"></p><h1 id="title"></h1><p class="subtitle" id="subtitle"></p><div class="notice"><span class="indicator" aria-hidden="true"></span><div><h2 id="phase" aria-live="polite"></h2><p id="release"></p></div></div><p id="error" role="alert" hidden></p><div class="actions"><button id="start" type="button"></button><button id="restart" type="button"></button><button id="stop" type="button"></button><button id="cancel" type="button"></button></div><hr><p id="updates" aria-live="polite"></p><div class="actions"><button id="check" type="button"></button><button id="native-update" type="button"></button></div><hr><section class="policy" aria-labelledby="policy-title"><h2 id="policy-title"></h2><p class="policy-intro" id="policy-intro"></p><h3 id="protected-title"></h3><ul class="policy-list" id="protected-list"></ul><p class="policy-note" id="protected-note"></p><label class="policy-label" for="block-input" id="blocks-label"></label><ul class="policy-list" id="blocks-list"></ul><div class="policy-row"><input id="block-input" type="text" autocomplete="off"><button id="add-block" type="button"></button></div><h3 id="hosts-label"></h3><ul class="policy-list" id="hosts-list"></ul><p class="policy-warning" id="allowlist-warning"></p><div class="policy-row"><input id="host-input" type="text" autocomplete="off"><input id="label-input" type="text" autocomplete="off"><button id="add-host" type="button"></button></div><p id="policy-error" role="alert" hidden></p><p class="policy-note" id="restart-required" role="status" hidden></p><div class="actions"><button id="save-policy" type="button"></button><button id="reset-policy" type="button"></button></div></section><label class="background"><input id="background" type="checkbox"><span id="background-copy"></span></label></section>`;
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
element("hosts-label").textContent = copy.allowedHosts;
element("add-host").textContent = copy.addHost;
element<HTMLInputElement>("host-input").placeholder = copy.hostPlaceholder;
element<HTMLInputElement>("label-input").placeholder = copy.labelPlaceholder;
element("allowlist-warning").textContent = copy.allowlistWarning;
element("restart-required").textContent = copy.restartRequired;
element("save-policy").textContent = copy.savePolicy;
element("reset-policy").textContent = copy.resetPolicy;
let status: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
  restart_required: false,
};
interface PolicyView {
  protected: string[];
  additionalBlocks: string[];
  allowedHosts: { address: string; label: string | null }[];
}
let policy: PolicyDraft = structuredClone(defaultPolicy);
let policyDirty = false;
function policyInvalid(): boolean {
  const blocksOk = policy.additionalBlocks.every(validBlock);
  const hostsOk = policy.allowedHosts.every((host) => validHost(host.address));
  const invalid = !blocksOk || !hostsOk;
  element("policy-error").hidden = !invalid;
  element("policy-error").textContent = invalid ? copy.policyInvalid : "";
  return invalid;
}
function renderPolicy() {
  element("restart-required").hidden = !status.restart_required;
  element<HTMLButtonElement>("save-policy").disabled =
    pending || policyInvalid();
  element<HTMLButtonElement>("reset-policy").disabled = pending;
  element<HTMLInputElement>("block-input").disabled = pending;
  element<HTMLInputElement>("host-input").disabled = pending;
  element<HTMLInputElement>("label-input").disabled = pending;
  for (const id of ["add-block", "add-host"] as const)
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
function renderHosts() {
  renderList(
    "hosts-list",
    policy.allowedHosts.map((host, index) => ({
      text: host.address,
      secondary: host.label,
      removable: () => {
        policy.allowedHosts.splice(index, 1);
        policyDirty = true;
        renderHosts();
        renderPolicy();
      },
    })),
    copy.remove,
  );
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
  } finally {
    pending = false;
    await refresh();
  }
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
element<HTMLInputElement>("background").addEventListener(
  "change",
  () =>
    void command("set_background", {
      enabled: element<HTMLInputElement>("background").checked,
    }),
);
element("add-block").addEventListener("click", () => {
  const input = element<HTMLInputElement>("block-input");
  if (!validBlock(input.value)) return;
  policy.additionalBlocks.push(input.value.trim());
  policyDirty = true;
  input.value = "";
  renderBlocks();
  renderPolicy();
});
element("add-host").addEventListener("click", () => {
  const input = element<HTMLInputElement>("host-input");
  if (!validHost(input.value)) return;
  policy.allowedHosts.push({
    address: input.value.trim(),
    label: element<HTMLInputElement>("label-input").value.trim(),
  });
  policyDirty = true;
  input.value = "";
  element<HTMLInputElement>("label-input").value = "";
  renderHosts();
  renderPolicy();
});
async function loadPolicy() {
  try {
    const view = await invoke<PolicyView>("get_network_policy");
    renderProtected(view.protected);
    if (!policyDirty) {
      policy = {
        additionalBlocks: [...view.additionalBlocks],
        allowedHosts: view.allowedHosts.map((host) => ({
          address: host.address,
          label: host.label ?? "",
        })),
      };
      renderBlocks();
      renderHosts();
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
      allowedHosts: policy.allowedHosts.map((host) => ({
        address: host.address,
        ...(host.label ? { label: host.label } : {}),
      })),
    },
  }).then(() => {
    policyDirty = false;
  });
});
element("reset-policy").addEventListener("click", () => {
  policy = structuredClone(defaultPolicy);
  policyDirty = true;
  renderBlocks();
  renderHosts();
  renderPolicy();
});
for (const id of ["block-input", "host-input"] as const)
  element(id).addEventListener("input", () => renderPolicy());
render();
void loadPolicy();
void refresh().then(() => {
  if (status.phase === "idle" && status.failure === null) void command("start");
});
const poll = setInterval(() => void refresh(), 1000);
window.addEventListener("pagehide", () => clearInterval(poll), { once: true });
