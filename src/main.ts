import { invoke } from "@tauri-apps/api/core";
import { copy } from "./copy";
import { actions, type Status, updateText } from "./model";
import "./style.css";

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing startup root");
root.innerHTML = `<section class="setup"><p class="eyebrow" id="eyebrow"></p><h1 id="title"></h1><p class="subtitle" id="subtitle"></p><div class="notice"><span class="indicator" aria-hidden="true"></span><div><h2 id="phase" aria-live="polite"></h2><p id="release"></p></div></div><p id="error" role="alert" hidden></p><div class="actions"><button id="start" type="button"></button><button id="restart" type="button"></button><button id="stop" type="button"></button><button id="cancel" type="button"></button></div><hr><p id="updates" aria-live="polite"></p><div class="actions"><button id="check" type="button"></button><button id="native-update" type="button"></button></div><label class="background"><input id="background" type="checkbox"><span id="background-copy"></span></label></section>`;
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
let status: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
};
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
async function command(name: string, args?: Record<string, boolean>) {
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
render();
void refresh().then(() => {
  if (status.phase === "idle" && status.failure === null) void command("start");
});
const poll = setInterval(() => void refresh(), 1000);
window.addEventListener("pagehide", () => clearInterval(poll), { once: true });
