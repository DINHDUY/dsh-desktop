import { describe, expect, it } from "vitest";
import {
  actions,
  type Status,
  updateText,
  validBlock,
  validHost,
} from "../src/model";

const base: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
  restart_required: false,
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
  it("pre-checks blocks and hosts without accepting hostnames or broad host routes", () => {
    expect(validBlock("172.20.0.0/16")).toBe(true);
    expect(validBlock("192.168.0.0/32")).toBe(true);
    expect(validBlock("172.20.0.0/33")).toBe(false);
    expect(validBlock("172.20.0.0")).toBe(false);
    expect(validBlock("printer.local/32")).toBe(false);
    expect(validHost("192.168.1.50")).toBe(true);
    expect(validHost("192.168.1.50/32")).toBe(true);
    expect(validHost("192.168.1.50/24")).toBe(false);
    expect(validHost("printer.local")).toBe(false);
    expect(validHost("256.1.1.1")).toBe(false);
  });
  it("reports staged updates and recovery with owned copy", () => {
    expect(updateText("ready")).toContain(
      "Restart when your session is finished",
    );
    expect(updateText("rolled_back")).toContain("sessions were restored");
    expect(updateText("<script>")).not.toContain("<script>");
  });
});
