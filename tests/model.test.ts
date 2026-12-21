import { describe, expect, it } from "vitest";
import {
  actions,
  isCgnat,
  isPrivate,
  parsePorts,
  recoveryAction,
  type Status,
  updateText,
  validBlock,
  validEndpoint,
} from "../src/model";

const base: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
  restart_required: false,
  steps: [],
};
describe("setup actions", () => {
  it("keeps restart behind a ready session and permits cancellation during setup", () => {
    expect(actions(base)).toMatchObject({
      start: true,
      restart: false,
      cancel: false,
    });
    expect(actions({ ...base, phase: "starting" })).toMatchObject({
      busy: true,
      start: false,
      restart: false,
      cancel: true,
    });
    expect(actions({ ...base, phase: "ready" })).toMatchObject({
      start: false,
      restart: true,
      stop: true,
    });
    expect(actions({ ...base, phase: "failed" })).toMatchObject({
      start: true,
      restart: false,
    });
  });
  it("pre-checks blocks without accepting hostnames or broad host routes", () => {
    expect(validBlock("172.20.0.0/16")).toBe(true);
    expect(validBlock("192.168.0.0/32")).toBe(true);
    expect(validBlock("172.20.0.0/33")).toBe(false);
    expect(validBlock("172.20.0.0")).toBe(false);
    expect(validBlock("printer.local/32")).toBe(false);
  });
  it("classifies private and carrier-NAT address space by octet", () => {
    expect(isPrivate("10.1.2.3")).toBe(true);
    expect(isPrivate("172.16.0.1")).toBe(true);
    expect(isPrivate("172.31.255.254")).toBe(true);
    expect(isPrivate("172.15.0.1")).toBe(false);
    expect(isPrivate("172.32.0.1")).toBe(false);
    expect(isPrivate("192.168.1.1")).toBe(true);
    expect(isPrivate("8.8.8.8")).toBe(false);
    expect(isPrivate("100.64.0.1")).toBe(false);
    expect(isCgnat("100.64.0.1")).toBe(true);
    expect(isCgnat("100.127.255.254")).toBe(true);
    expect(isCgnat("100.63.255.255")).toBe(false);
    expect(isCgnat("100.128.0.1")).toBe(false);
    expect(isCgnat("100.68.97.86")).toBe(true); // Tailscale space
  });
  it("parses exact port lists with bounds, ordering and duplicates refused", () => {
    expect(parsePorts("443")).toEqual([443]);
    expect(parsePorts(" 8443,443 , 80 ")).toEqual([80, 443, 8443]);
    expect(parsePorts("")).toBeNull();
    expect(parsePorts("0")).toBeNull();
    expect(parsePorts("65536")).toBeNull();
    expect(parsePorts("443,443")).toBeNull();
    expect(parsePorts("http")).toBeNull();
    expect(parsePorts("1,2,3,4,5,6,7,8")).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    expect(parsePorts("1,2,3,4,5,6,7,8,9")).toBeNull();
  });
  it("requires RFC1918 addresses with exact ports on the ordinary channel", () => {
    expect(validEndpoint("192.168.1.50", "TCP", "443", false)).toBe(true);
    expect(validEndpoint("192.168.1.50/32", "UDP", "53", false)).toBe(true);
    expect(validEndpoint("192.168.1.50/24", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("printer.local", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("256.1.1.1", "TCP", "443", false)).toBe(false);
    // Public and out-of-channel addresses need no exception at all.
    expect(validEndpoint("100.68.97.86", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("8.8.8.8", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("192.168.1.50", "TCP", "", false)).toBe(false);
    expect(validEndpoint("192.168.1.50", "ICMP" as "TCP", "443", false)).toBe(
      false,
    );
  });
  it("rejects the address classes the native policy blackholes without exception", () => {
    expect(validEndpoint("127.0.0.1", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("0.0.0.0", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("224.0.0.1", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("239.1.2.3", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("255.255.255.255", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("169.254.10.1", "TCP", "443", false)).toBe(false);
    expect(validEndpoint("10.89.0.5", "TCP", "443", false)).toBe(false); // desktop subnet
    expect(validEndpoint("10.89.0.5", "TCP", "443", true)).toBe(false);
  });
  it("routes shared CGNAT addresses to the dedicated bounded channel only", () => {
    expect(validEndpoint("100.68.97.86", "TCP", "443", true)).toBe(true);
    expect(validEndpoint("100.68.97.86/32", "UDP", "53", true)).toBe(true);
    expect(validEndpoint("100.68.97.86/24", "TCP", "443", true)).toBe(false);
    expect(validEndpoint("192.168.1.50", "TCP", "443", true)).toBe(false);
    expect(validEndpoint("100.63.1.1", "TCP", "443", true)).toBe(false);
    expect(validEndpoint("printer.local", "TCP", "443", true)).toBe(false);
    expect(validEndpoint("100.68.97.86", "TCP", "443", false)).toBe(false);
  });
  it("reports staged updates and recovery with owned copy", () => {
    expect(updateText("ready")).toContain(
      "Restart when your session is finished",
    );
    expect(updateText("rolled_back")).toContain("sessions were restored");
    expect(updateText("<script>")).not.toContain("<script>");
  });
});

describe("recovery actions", () => {
  const f = (code: string) => ({ code, message: "" });
  it("maps each recoverable failure code to exactly one action", () => {
    expect(recoveryAction(f("authorization_required"))).toMatchObject({
      kind: "podmanInstall",
    });
    expect(recoveryAction(f("provider_missing"))).toMatchObject({
      kind: "helperInstall",
    });
    expect(recoveryAction(f("connection_busy"))).toMatchObject({
      kind: "stopMachine",
    });
  });
  it("offers no recovery for unrelated or absent failures", () => {
    expect(recoveryAction(f("operation"))).toBeNull();
    expect(recoveryAction(f("cancelled"))).toBeNull();
    expect(recoveryAction(f("ownership_conflict"))).toBeNull();
    expect(recoveryAction(f(""))).toBeNull();
  });
});
