import { copy } from "./copy";
export type Phase = keyof typeof copy.phases;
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
 * The label is display-only; the native controller validates and executes. */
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
      return { kind: "podmanInstall", label: "Install Podman" };
    // The pinned compose helper could not be resolved at all.
    case "provider_missing":
      return { kind: "helperInstall", label: "Install compose helper" };
    // Only one Podman VM can run at a time on this platform; stopping the
    // foreign machine frees the slot for the app machine.
    case "connection_busy":
      return { kind: "stopMachine", label: "Stop the other Podman machine" };
    default:
      return null;
  }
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
