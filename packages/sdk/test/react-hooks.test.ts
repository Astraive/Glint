// SDK-002: what the hooks render while the host changes under them. React
// renders into happy-dom, and the host is the SDK's in-memory mock.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { CapabilityAvailability, CapabilityId, EventReading } from "@glint/types";
import {
  GlintProvider,
  useAudio,
  useBattery,
  useCapabilities,
  useClock,
  useGlint,
  useNetwork,
  useThemeContext,
  useWorkspaces,
} from "@glint/sdk/react";
import { Window } from "happy-dom";
import { act, createElement, type ReactElement } from "react";
import { createRoot } from "react-dom/client";
import { createGlintClient } from "../src/index.ts";
import { createMockHost, type MockHost } from "../src/mock.ts";

const window = new Window();
Object.assign(globalThis, {
  window,
  document: window.document,
  HTMLElement: window.HTMLElement,
  IS_REACT_ACT_ENVIRONMENT: true,
});
after(() => window.close());

type State = CapabilityAvailability["state"];
const capabilities = (state: State): Partial<Record<CapabilityId, State>> => ({
  "system.audio.read": state,
  "system.audio.write": state,
  "system.battery.read": state,
  "system.network.read": state,
  "desktop.workspaces.read": state,
  "desktop.workspaces.switch": state,
});
const readings: EventReading[] = [
  { topic: "audio", percent: 40, muted: false },
  { topic: "battery", percent: 80, charging: true },
  { topic: "clock", unixSeconds: 60 },
  { topic: "network", online: true },
  { topic: "workspaces", active: 2, count: 3 },
];

function Surface(): ReactElement {
  const audio = useAudio();
  const battery = useBattery();
  const clock = useClock();
  const network = useNetwork();
  const workspaces = useWorkspaces();
  const context = useThemeContext();
  const { stateOf } = useCapabilities("system.audio.write", "system.network.toggle");
  const glint = useGlint();
  const line = (name: string, reading: { state: string; value?: unknown }) =>
    createElement(
      "p",
      { id: name, key: name },
      `${reading.state}${"value" in reading ? ` ${JSON.stringify(reading.value)}` : ""}`,
    );
  return createElement(
    "main",
    null,
    line("audio", audio),
    line("battery", battery),
    line("clock", clock),
    line("network", network),
    line("workspaces", workspaces),
    line("context", { state: context.state }),
    line("write", { state: stateOf("system.audio.write") }),
    line("wifi", { state: stateOf("system.network.toggle") }),
    createElement("button", {
      type: "button",
      id: "mute",
      disabled: audio.state !== "ready",
      "aria-pressed": "value" in audio && audio.value.muted,
      onClick: () => void audio.setMuted(true),
    }),
    createElement("button", {
      type: "button",
      id: "open",
      onClick: () => void glint.surfaces.toggle("launcher"),
    }),
    createElement("button", {
      type: "button",
      id: "again",
      onClick: () => {
        for (const hook of [audio, battery, clock, network, workspaces, context]) hook.reconnect();
      },
    }),
  );
}

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 5)));

async function show(mock: MockHost) {
  const container = window.document.createElement("div");
  const root = createRoot(container as unknown as Element);
  const client = createGlintClient(mock.bridge);
  await act(() => {
    root.render(createElement(GlintProvider, { client }, createElement(Surface)));
  });
  const element = (id: string) => {
    const found = container.querySelector(`#${id}`);
    if (!found) assert.fail(`${id} is not rendered`);
    return found;
  };
  return {
    first: container.textContent,
    text: (id: string) => element(id).textContent,
    mute: () => element("mute"),
    click: async (id: string) => {
      await act(() => {
        element(id).dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      await settle();
    },
    leave: () => act(() => root.unmount()),
  };
}

const topics = ["audio", "battery", "network", "workspaces"];

test("loading comes first, then the values of the host and working controls", async () => {
  const mock = createMockHost({
    capabilities: capabilities("supported"),
    readings,
    surfaces: ["launcher"],
  });
  const page = await show(mock);
  await settle();
  assert.equal(page.text("audio"), 'ready {"topic":"audio","percent":40,"muted":false}');
  assert.equal(page.text("clock"), 'ready {"topic":"clock","unixSeconds":60}');
  for (const id of [...topics, "context", "write"]) assert.match(page.text(id) ?? "", /^ready/);
  assert.equal(page.text("wifi"), "unavailable");

  await page.click("open");
  assert.deepEqual([...mock.shown], ["launcher"]);
  await page.click("mute");
  assert.equal(page.mute().getAttribute("aria-pressed"), "true");
  assert.equal(page.text("audio"), 'ready {"topic":"audio","percent":40,"muted":true}');
  await page.leave();
});

test("nothing is shown as a value before the host has answered", async () => {
  const mock = createMockHost();
  const never = { ...mock.bridge, subscribe: () => new Promise<never>(() => {}) };
  const page = await show({ ...mock, bridge: never });
  await settle();
  for (const id of [...topics, "clock"]) assert.equal(page.text(id), "loading");
  assert.equal(page.mute().hasAttribute("disabled"), true);
  await page.leave();
});

test("denied and unavailable readings have no value", async () => {
  for (const [state, shown] of [
    ["permission-required", "permission-denied"],
    ["unavailable", "unavailable"],
  ] as const) {
    const page = await show(createMockHost({ capabilities: capabilities(state), readings }));
    await settle();
    for (const id of topics) assert.equal(page.text(id), shown);
    assert.equal(page.text("write"), shown);
    await page.leave();
  }
});

test("losing a capability disables the control in the same turn, without a request", async () => {
  const mock = createMockHost({ capabilities: capabilities("supported"), readings });
  const page = await show(mock);
  await settle();
  assert.equal(page.mute().hasAttribute("disabled"), false);
  // No waiting: the render follows the message.
  await act(() => mock.setCapability("system.audio.write", "read-only"));
  assert.match(page.text("audio") ?? "", /^read-only /);
  assert.equal(page.text("write"), "read-only");
  assert.equal(page.mute().hasAttribute("disabled"), true);
  await act(() => mock.setCapability("system.audio.read", "permission-required"));
  assert.equal(page.text("audio"), "permission-denied");
  await page.click("mute");
  assert.ok(mock.requests.every((request) => request.method !== "system.audio.set"));
  await page.leave();
});

test("a host that goes away and comes back", async () => {
  const mock = createMockHost({ capabilities: capabilities("supported"), readings });
  const page = await show(mock);
  await settle();
  await act(() => mock.connect(false));
  for (const id of [...topics, "clock"]) assert.equal(page.text(id), "unavailable");
  mock.connect(true);
  mock.setReading({ topic: "battery", percent: 5, charging: false });
  await page.click("again");
  assert.equal(page.text("battery"), 'ready {"topic":"battery","percent":5,"charging":false}');
  for (const id of [...topics, "clock"]) assert.match(page.text(id) ?? "", /^ready/);
  await page.leave();
});
