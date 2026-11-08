import { describe, expect, it } from "vitest";
import { actions, type Status, updateText } from "../src/model";

const base: Status = {
  phase: "idle",
  failure: null,
  update: "",
  release: null,
  background: false,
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
  it("reports staged updates and recovery with owned copy", () => {
    expect(updateText("ready")).toContain(
      "Restart when your session is finished",
    );
    expect(updateText("rolled_back")).toContain("sessions were restored");
    expect(updateText("<script>")).not.toContain("<script>");
  });
});
