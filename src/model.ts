import { copy } from "./copy";
export type Phase = keyof typeof copy.phases;
export interface Status {
  phase: Phase;
  failure: { code: string; message: string } | null;
  update: string;
  release: string | null;
  background: boolean;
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
