import { describe, expect, it } from "vitest";
import { copy } from "../src/copy";
import {
  absoluteFolderPath,
  actions,
  dataMountView,
  displayView,
  isCgnat,
  isPrivate,
  mountRowState,
  parsePorts,
  recoveryAction,
  type Status,
  stepProgress,
  updateText,
  validBlock,
  validEndpoint,
  validMountName,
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
  it("accepts absolute POSIX and Windows drive paths but rejects UNC paths", () => {
    expect(absoluteFolderPath("/tmp/alice/data")).toBe(true);
    expect(absoluteFolderPath("C:\\Users\\alice\\data")).toBe(true);
    expect(absoluteFolderPath("D:/shared/data")).toBe(true);
    expect(absoluteFolderPath("\\\\server\\share\\data")).toBe(false);
    expect(absoluteFolderPath("relative/data")).toBe(false);
  });
  it("distinguishes a live host mount from a pending or stopped one", () => {
    const ready = { ...base, phase: "ready" } satisfies Status;
    expect(dataMountView("/new", "/new", ready)).toEqual({
      rows: [{ path: "/new", state: "Active" }],
      notice: copy.dataMountActiveNotice,
    });
    expect(dataMountView("/new", "/old", ready)).toEqual({
      rows: [
        { path: "/old", state: "Active" },
        { path: "/new", state: "Saved — restart required" },
      ],
      notice: copy.dataMountPending,
    });
    expect(dataMountView(null, "/old", ready)).toEqual({
      rows: [{ path: "/old", state: "Active" }],
      notice: copy.dataMountRemovedPending,
    });
    expect(dataMountView(null, null, ready).rows).toEqual([]);
    expect(dataMountView("/new", "/new", base)).toEqual({
      rows: [{ path: "/new", state: "Saved" }],
      notice: copy.dataMountStopped,
    });
    expect(
      dataMountView("/new", "/old", { ...base, phase: "starting" }),
    ).toEqual({
      rows: [{ path: "/new", state: "Saved" }],
      notice: copy.dataMountNotReady,
    });
    expect(
      dataMountView("/new", "/new", {
        ...ready,
        failure: { code: "controller", message: "Unavailable" },
      }),
    ).toEqual({
      rows: [{ path: "/new", state: "Saved" }],
      notice: copy.dataMountUnknown,
    });
    expect(
      dataMountView("/new", "/new", {
        ...ready,
        failure: { code: "update", message: "Update check failed" },
      }).rows[0].state,
    ).toBe("Active");
  });
  it("shows active, replacement and removed named mounts distinctly", () => {
    const ready = { ...base, phase: "ready" } satisfies Status;
    expect(validMountName("projects-1.data")).toBe(true);
    for (const name of [
      "",
      "../escape",
      "/data",
      ".hidden",
      "a/b",
      "a".repeat(65),
    ])
      expect(validMountName(name)).toBe(false);
    expect(mountRowState("/new", "/new", ready)).toEqual({
      state: "Active",
      activePath: null,
    });
    expect(mountRowState("/new", "/old", ready)).toEqual({
      state: "Saved — restart required",
      activePath: "/old",
    });
    expect(mountRowState(null, "/old", ready)).toEqual({
      state: "Active — removal pending",
      activePath: "/old",
    });
    expect(mountRowState(null, null, ready)).toEqual({
      state: "Not mapped",
      activePath: null,
    });
    expect(mountRowState("/new", "/old", { ...base, phase: "failed" })).toEqual(
      { state: "Saved", activePath: null },
    );
    expect(
      mountRowState("/new", "/old", {
        ...ready,
        failure: { code: "controller", message: "Unavailable" },
      }),
    ).toEqual({ state: "Saved", activePath: null });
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

describe("startup display states", () => {
  const s = (over: Partial<Status>): Status => ({ ...base, ...over });
  it("agrees headline, icon and semantics with the lifecycle state", () => {
    expect(displayView(s({ phase: "ready" }))).toMatchObject({
      icon: "ready",
      title: copy.states.running.title,
      busy: false,
    });
    const starting = displayView(
      s({ phase: "starting", steps: [{ id: "containers", state: "running" }] }),
    );
    expect(starting).toMatchObject({
      icon: "activity",
      title: copy.states.starting.title,
      busy: true,
    });
    // The supporting line describes the active step in plain language.
    expect(starting.supporting).toBe(copy.activities.containers);
    expect(displayView(s({ phase: "stopping" }))).toMatchObject({
      title: copy.states.stopping.title,
      icon: "activity",
    });
    expect(displayView(s({ phase: "recovering" }))).toMatchObject({
      title: copy.states.recovering.title,
      busy: true,
    });
  });
  it("presents recoverable failures with a plain title and error icon", () => {
    const view = displayView(
      s({
        phase: "failed",
        failure: {
          code: "connection_busy",
          message: "machine start timed out",
        },
      }),
    );
    expect(view).toMatchObject({ icon: "error" });
    expect(view.title).toBe(copy.failures.connection_busy.title);
    expect(view.supporting).toContain("pause another Podman workload");
  });
  it("falls back to neutral failure copy for unknown codes", () => {
    const view = displayView(
      s({
        phase: "failed",
        failure: { code: "ownership_conflict", message: "x" },
      }),
    );
    expect(view.icon).toBe("error");
    expect(view.title).toBe(copy.states.failureDefault.title);
    expect(view.supporting).toBe(copy.states.failureDefault.supporting);
  });
  it("reports honest step-based progress", () => {
    const running = [
      { id: "podman" as const, state: "done" as const },
      { id: "images" as const, state: "running" as const },
    ];
    expect(stepProgress(s({ steps: running }), false)).toEqual({
      current: 2,
      total: 2,
      done: 1,
    });
    // An in-flight start command counts as step one before any status lands.
    expect(stepProgress(s({ steps: [] }), true)).toEqual({
      current: 1,
      total: 0,
      done: 0,
    });
  });
});
