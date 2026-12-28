import { copy } from "./copy";
export type Phase =
  | "idle"
  | "provisioning"
  | "importing"
  | "starting"
  | "ready"
  | "stopping"
  | "recovering"
  | "failed";
export type StepId = keyof typeof copy.steps;
export type StepState = "pending" | "running" | "done" | "failed";
/** One lifecycle step as reported by the native controller. */
export interface StepEntry {
  id: StepId;
  state: StepState;
}
export interface Status {
  phase: Phase;
  failure: { code: string; message: string } | null;
  update: string;
  release: string | null;
  background: boolean;
  restart_required: boolean;
  steps: StepEntry[];
}
/** One redacted diagnostic line from the native log feed. */
export interface LogEntry {
  source: string;
  line: string;
}
/** Transport protocol of an endpoint exception. */
export type EndpointProtocol = "TCP" | "UDP";
/** One allowed endpoint service in the editable form.
 * Labels are display-only; exact ports are the only access granted. */
export interface AllowedEndpointEntry {
  address: string;
  protocol: EndpointProtocol;
  /** Exact ports, 1..=65535; there is no all-ports option. */
  ports: number[];
  label: string;
}
/** The user-editable part of the network policy. Baseline ranges are fixed. */
export interface PolicyDraft {
  additionalBlocks: string[];
  allowedEndpoints: AllowedEndpointEntry[];
  /** Bounded narrow exceptions inside the protected CGNAT blackhole. */
  cgnatEndpoints: AllowedEndpointEntry[];
}
export const defaultPolicy: PolicyDraft = {
  additionalBlocks: [],
  allowedEndpoints: [],
  cgnatEndpoints: [],
};
/** The protected shared carrier-NAT space (RFC 6598, includes Tailscale). */
export function isCgnat(text: string): boolean {
  const [address] = text.trim().split("/");
  const [a, b] = (address ?? "").split(".").map(Number);
  return a === 100 && b >= 64 && b <= 127;
}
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
/** Accept POSIX paths and local Windows drive paths, but not UNC shares. */
export function absoluteFolderPath(text: string): boolean {
  return text.startsWith("/") || /^[A-Za-z]:[\\/]/.test(text);
}
export function dataMountView(
  configured: string | null,
  applied: string | null,
  status: Pick<Status, "phase" | "failure">,
): { rows: { path: string; state: string }[]; notice: string } {
  const ready =
    status.phase === "ready" && status.failure?.code !== "controller";
  if (!ready) {
    return {
      rows: configured
        ? [{ path: configured, state: copy.dataMountSaved }]
        : [],
      notice:
        status.failure?.code === "controller"
          ? copy.dataMountUnknown
          : status.phase === "idle"
            ? copy.dataMountStopped
            : copy.dataMountNotReady,
    };
  }
  const rows: { path: string; state: string }[] = applied
    ? [{ path: applied, state: copy.dataMountActive }]
    : [];
  if (configured !== applied) {
    if (configured)
      rows.push({ path: configured, state: copy.dataMountPendingState });
    return {
      rows,
      notice: configured ? copy.dataMountPending : copy.dataMountRemovedPending,
    };
  }
  return {
    rows,
    notice: configured ? copy.dataMountActiveNotice : copy.dataMountNone,
  };
}
export interface NamedMount {
  name: string;
  path: string;
}
export function validMountName(name: string): boolean {
  return /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(name);
}
export function mountRowState(
  configured: string | null,
  applied: string | null,
  status: Pick<Status, "phase" | "failure">,
): { state: string; activePath: string | null } {
  const ready =
    status.phase === "ready" && status.failure?.code !== "controller";
  if (!ready)
    return {
      state: configured ? copy.dataMountSaved : copy.mountNotMapped,
      activePath: null,
    };
  if (configured === applied)
    return {
      state: configured ? copy.dataMountActive : copy.mountNotMapped,
      activePath: null,
    };
  return {
    state: configured
      ? copy.dataMountPendingState
      : copy.namedMountRemovalPending,
    activePath: applied,
  };
}
/** True inside RFC1918 private space, the ordinary exception channel. */
export function isPrivate(text: string): boolean {
  const octets = text.trim().split(".").map(Number);
  if (octets.length !== 4 || octets.some((octet) => Number.isNaN(octet)))
    return false;
  if (octets[0] === 10) return true;
  if (octets[0] === 172 && octets[1] >= 16 && octets[1] <= 31) return true;
  return octets[0] === 192 && octets[1] === 168;
}
/** Maximum exact ports per endpoint entry; mirrors the native bound. */
export const PORTS_PER_ENDPOINT_LIMIT = 8;
/** Parse an exact port list: comma-separated, 1..=65535, no duplicates. */
export function parsePorts(text: string): number[] | null {
  const parts = text
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (parts.length === 0 || parts.length > PORTS_PER_ENDPOINT_LIMIT)
    return null;
  const ports: number[] = [];
  for (const part of parts) {
    if (!/^\d{1,5}$/.test(part)) return null;
    const port = Number(part);
    if (port < 1 || port > 65535 || ports.includes(port)) return null;
    ports.push(port);
  }
  return ports.sort((a, b) => a - b);
}
/**
 * Convenience pre-check only; the native controller validates
 * authoritatively. It mirrors the controller's address-class, subnet and
 * exact-port rules so an entry the native policy would refuse never enters
 * the draft: loopback, unspecified, multicast, broadcast, link-local and the
 * desktop subnet (10.89.*) are never exceptable; ordinary endpoints must sit
 * inside RFC1918 space (public addresses already have egress); the shared
 * channel only accepts 100.64.0.0/10.
 */
export function validEndpoint(
  address: string,
  protocol: EndpointProtocol,
  portsText: string,
  cgnat: boolean,
): boolean {
  const [raw, prefix] = address.trim().split("/");
  if (!IPV4.test(raw ?? "")) return false;
  if (prefix !== undefined && prefix !== "32") return false;
  if (protocol !== "TCP" && protocol !== "UDP") return false;
  if (parsePorts(portsText) === null) return false;
  const [a, b, c] = (raw ?? "").split(".").map(Number);
  if (
    a === 127 || // loopback
    (a === 0 && b === 0 && c === 0) || // unspecified
    (a >= 224 && a <= 239) || // multicast
    (a === 255 && b === 255 && c === 255) || // broadcast
    (a === 169 && b === 254) || // link-local
    (a === 10 && b === 89) // the desktop subnet itself
  )
    return false;
  return cgnat ? isCgnat(raw ?? "") : isPrivate(raw ?? "");
}
/** Derive enabled actions from observable lifecycle state. */
/** One-click first-run remediation offered next to a failure alert.
 * Labels are display-only; the native controller validates and executes. */
export interface RecoveryAction {
  kind: "podmanInstall" | "helperInstall" | "stopMachine";
  label: string;
}
/** Maps a failure code to its single recovery action; unrelated codes
 * (download cancellation, ownership, policy, updates) never offer one. */
export function recoveryAction(failure: {
  code: string;
  message: string;
}): RecoveryAction | null {
  switch (failure.code) {
    // Podman is absent and the verified installer was handed to the OS.
    case "authorization_required":
      return { kind: "podmanInstall", label: copy.recovery.podmanInstall };
    // The pinned compose helper could not be resolved at all.
    case "provider_missing":
      return { kind: "helperInstall", label: copy.recovery.helperInstall };
    // Only one Podman VM can run at a time on this platform; stopping the
    // foreign machine frees the slot for the app machine.
    case "connection_busy":
      return { kind: "stopMachine", label: copy.recovery.stopMachine };
    default:
      return null;
  }
}
/** Failure codes whose condition is stable and documented: they present a
 * plain-language cause, a session-safety statement, and a primary action. */
const RECOVERABLE_CODES = new Set([
  "authorization_required",
  "provider_missing",
  "connection_busy",
]);
/** Plain-language cause of a known first-run failure code, or null. */
export function failureText(
  code: string,
): { title: string; supporting: string } | null {
  if (Object.hasOwn(copy.failures, code))
    return copy.failures[code as keyof typeof copy.failures];
  return null;
}
/** Icon/semantics of the single prominent status card. Every visual state
 * derives from one display state so headline and indicator always agree. */
export interface Display {
  icon: "opening" | "activity" | "ready" | "stopped" | "error";
  title: string;
  supporting: string;
  busy: boolean;
}
/** Derives the startup card presentation from one lifecycle state: title,
 * supporting sentence, icon semantics and busy flag always agree. */
export function displayView(status: Status): Display {
  const failure = status.failure;
  if (failure !== null) {
    const known = RECOVERABLE_CODES.has(failure.code)
      ? failureText(failure.code)
      : null;
    const copyState = known ?? copy.states.failureDefault;
    return {
      icon: "error",
      title: copyState.title,
      supporting: copyState.supporting,
      busy: false,
    };
  }
  const steps = status.steps ?? [];
  switch (status.phase) {
    case "idle":
      return {
        icon: "stopped",
        title: copy.states.running.title,
        supporting: copy.states.running.supporting,
        busy: false,
      };
    case "provisioning":
    case "importing":
    case "starting":
    case "stopping":
    case "recovering": {
      const activity = steps.find((entry) => entry.state === "running");
      const supporting =
        activity !== undefined && Object.hasOwn(copy.activities, activity.id)
          ? copy.activities[activity.id as StepId]
          : copy.states[status.phase].supporting;
      return {
        icon: "activity",
        title: copy.states[status.phase].title,
        supporting,
        busy: true,
      };
    }
    case "ready": {
      // A reported Ready release is running; the window presents it either
      // as the fresh "opening automatically" moment or the management view.
      return {
        icon: "ready",
        title: copy.states.running.title,
        supporting: copy.states.running.supporting,
        busy: false,
      };
    }
    case "failed":
      return {
        icon: "error",
        title: copy.states.failure.title,
        supporting:
          status.failure === null ? copy.states.failureDefault.supporting : "",
        busy: false,
      };
  }
}
/** Step ordinal for the progress summary: first unfinished step, else the
 * total. `pendingOperation` counts an in-flight start command as step 1 so
 * the pre-response window never shows all steps waiting. */
export function stepProgress(status: Status, pendingOperation: boolean) {
  const steps = status.steps ?? [];
  for (const [index, entry] of steps.entries()) {
    if (entry.state === "running" || entry.state === "failed")
      return {
        current: index + 1,
        total: steps.length,
        done: doneCount(steps),
      };
  }
  const done = doneCount(steps);
  if (pendingOperation) return { current: 1, total: steps.length, done: 0 };
  // Nothing running: the summary points at the next step to come.
  return {
    current: Math.min(done + 1, steps.length || 1),
    total: steps.length,
    done,
  };
}
function doneCount(steps: StepEntry[]): number {
  return steps.filter((entry) => entry.state === "done").length;
}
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
