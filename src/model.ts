import { copy } from "./copy";
export type Phase = keyof typeof copy.phases;
export interface Status {
  phase: Phase;
  failure: { code: string; message: string } | null;
  update: string;
  release: string | null;
  background: boolean;
  restart_required: boolean;
}
/** One allowed private host in the editable form. Labels are display-only. */
export interface AllowedHostEntry {
  address: string;
  label: string;
}
/** The user-editable part of the network policy. Baseline ranges are fixed. */
export interface PolicyDraft {
  additionalBlocks: string[];
  allowedHosts: AllowedHostEntry[];
}
export const defaultPolicy: PolicyDraft = {
  additionalBlocks: [],
  allowedHosts: [],
};
const IPV4 =
  /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;
/** Convenience pre-check only; the native controller validates authoritatively. */
export function validBlock(text: string): boolean {
  const [network, bits] = text.trim().split("/");
  return (
    IPV4.test(network ?? "") &&
    /^\d{1,2}$/.test(bits ?? "") &&
    Number(bits) <= 32
  );
}
/** Convenience pre-check only; hostnames and non-/32 routes are rejected natively. */
export function validHost(text: string): boolean {
  const [address, prefix] = text.trim().split("/");
  if (!IPV4.test(address ?? "")) return false;
  return prefix === undefined || prefix === "32";
}
/** Derive enabled actions from observable lifecycle state. */
export function actions(status: Status) {
  const busy = !["idle", "ready", "failed"].includes(status.phase);
  return {
    busy,
    start: !busy && status.phase !== "ready",
    stop: !busy && status.phase !== "idle",
    restart: !busy && status.phase === "ready",
    cancel: busy && status.phase !== "stopping",
  };
}
/** Prefer stable owned copy for known update states; arbitrary runtime text is never HTML. */
export function updateText(state: string): string {
  return Object.hasOwn(copy.updateStates, state)
    ? copy.updateStates[state as keyof typeof copy.updateStates]
    : copy.updateStates.failed;
}
