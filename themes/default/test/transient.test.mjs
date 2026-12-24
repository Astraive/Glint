// THM-003 and THM-007: messages, level displays and the calendar.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { audit, everything, focused, host, manifest, names, open, settle } from "./host.mjs";

const without = (...ids) =>
  Object.fromEntries(Object.entries(everything).filter(([id]) => !ids.includes(id)));
const last = (mock) => {
  const { method, params } = mock.requests.at(-1);
  return [method, params.id];
};

test("a message shows itself for a moment and never takes the focus", async () => {
  const mock = host();
  const page = await open("notification", mock);
  await settle(page);
  assert.equal((await page.text()).trim(), "", "nothing to say yet");
  assert.equal(mock.shown.size, 0);

  mock.setReading({ topic: "battery", percent: 18, charging: false });
  await page.until("document.body.innerText.includes('Battery low')");
  // The page asks for its window after it has the words.
  for (let looks = 0; looks < 20 && !mock.shown.has("notification"); looks += 1) await settle(page);
  assert.ok(mock.shown.has("notification"));
  // There is nothing to reach, and the focus stays where it was.
  assert.equal(await page.evaluate("document.activeElement === document.body"), true);
  assert.equal(
    await page.evaluate("document.querySelectorAll('button, a, input, [tabindex]').length"),
    0,
  );
  await page.key("Tab");
  assert.equal(await page.evaluate("document.activeElement === document.body"), true);
  assert.equal(await page.evaluate("document.querySelector('[aria-live=polite]') !== null"), true);

  // A newer one about the same thing takes its place; another one joins it.
  mock.setReading({ topic: "battery", percent: 9, charging: false });
  mock.setReading({ topic: "network", online: false });
  await page.until("document.querySelectorAll('.notice').length === 2");
  const text = await page.text();
  assert.ok(text.includes("Battery almost empty") && text.includes("Offline"), text);
  assert.ok(!text.includes("Battery low"), text);
  await settle(page, 5000);
  await page.until("document.querySelectorAll('.notice').length === 0");
  await settle(page);
  assert.deepEqual(last(mock), ["surfaces.close", "notification"]);
  assert.equal(mock.shown.size, 0);
  assert.deepEqual(page.problems, []);
  await page.close();

  const { behavior } = manifest.surfaces.notification;
  assert.equal(behavior, undefined, "the catalog's: no focus, hides after 5 s");
});

test("a message needs what the user allowed", async () => {
  const mock = host({ capabilities: without("system.battery.read", "system.network.read") });
  const page = await open("notification", mock);
  mock.setReading({ topic: "battery", percent: 5, charging: false });
  mock.setReading({ topic: "network", online: false });
  await settle(page, 400);
  assert.equal((await page.text()).trim(), "");
  assert.equal(mock.shown.size, 0);
  await page.close();
});

/** Says that a level was changed in Glint. */
const tell = (mock, level) =>
  mock.bridge.request({
    version: 1,
    requestId: "test",
    method: "theme.channel.publish",
    params: { channel: "level", value: level },
  });

test("status-tokens: a state has its colors, its own sign and a word", async () => {
  const values = {
    "status.warning.fill": "#112233",
    "status.warning.on-fill": "#fefefe",
    "status.success.fill": "#445566",
  };
  const mock = host({
    readings: [
      { topic: "battery", percent: 50, charging: false },
      { topic: "network", online: true },
    ],
    tokens: { scheme: "dark", values },
  });
  const page = await open("notification", mock);
  await settle(page);
  const signs = [];
  const steps = [
    [{ topic: "network", online: false }, "Attention: Offline", "rgb(17, 34, 51)"],
    [{ topic: "network", online: true }, "Done: Online again", "rgb(68, 85, 102)"],
    // These two have the theme's own colors.
    [{ topic: "battery", percent: 8, charging: false }, "Urgent: Battery almost empty"],
    [{ topic: "battery", percent: 8, charging: true }, "Note: Charging"],
  ];
  for (const [reading, words, color] of steps) {
    mock.setReading(reading);
    const title = "[...document.querySelectorAll('.notice-title')].at(-1)";
    await page.until(`${title}?.textContent === ${JSON.stringify(words)}`);
    const badge = `${title}.closest('.notice').querySelector('.badge')`;
    signs.push(await page.evaluate(`${badge}.querySelector('svg').innerHTML`));
    const fill = await page.evaluate(`getComputedStyle(${badge}).backgroundColor`);
    assert.notEqual(fill, "rgba(0, 0, 0, 0)", words);
    if (color) assert.equal(fill, color, words);
    await settle(page, 250);
    await audit(page, words);
  }
  assert.equal(new Set(signs).size, 4, "each state has a sign of its own");
  await page.close();
});

test("status-tokens: a muted volume has the colors, the sign and the word of a state", async () => {
  const { colorSchemes } = JSON.parse(readFileSync(new URL("../theme/tokens.json", import.meta.url), "utf8"));
  const show = async (scheme, values) => {
    const readings = [{ topic: "audio", percent: 55, muted: true }];
    const mock = host({ readings, tokens: { scheme, values } });
    const page = await open("volume-osd", mock, {
      media: [{ name: "prefers-color-scheme", value: scheme }],
    });
    await settle(page);
    await tell(mock, "volume");
    await page.until("document.body.innerText.includes('Muted')");
    const seen = await page.evaluate(`(() => {
      const state = document.querySelector(".osd-state");
      const { color } = getComputedStyle(state);
      const { stroke } = getComputedStyle(state.querySelector("svg"));
      return { color, stroke, sign: state.querySelector("svg").innerHTML };
    })()`);
    await settle(page, 250);
    await audit(page, `${scheme} muted`);
    assert.deepEqual(page.problems, []);
    await page.close();
    return seen;
  };
  const rgb = (hex) =>
    `rgb(${[1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16)).join(", ")})`;
  // The theme's own colors: silver on graphite and graphite on silver, without a hue.
  for (const scheme of ["dark", "light"]) {
    const own = colorSchemes[scheme]["status.info.text"];
    const { color, stroke, sign } = await show(scheme, {});
    assert.equal(color, rgb(own), scheme);
    assert.equal(stroke, color, "the sign has the same color");
    assert.ok(sign.includes("<rect"), "the sign of a note");
    const parts = color.match(/\d+/g).map(Number);
    assert.ok(Math.max(...parts) - Math.min(...parts) <= 12, `${color} is neutral`);
  }
  // And what a user's profile puts in their place.
  assert.equal((await show("dark", { "status.info.text": "#aabbcc" })).color, "rgb(170, 187, 204)");
});

for (const [level, reading, write, louder] of [
  ["volume", { topic: "audio", percent: 55, muted: false }, "system.audio.read", "Volume"],
  ["brightness", { topic: "brightness", percent: 55 }, "system.brightness.read", "Brightness"],
]) {
  const id = `${level}-osd`;
  test(`${id}: shows a change made in Glint, once, and only then`, async () => {
    const mock = host();
    const page = await open(id, mock);
    await settle(page);
    // The keys of the keyboard: the system shows its own display for them.
    mock.setReading(reading);
    await settle(page, 300);
    assert.equal((await page.text()).trim(), "");
    assert.equal(mock.shown.size, 0);

    await tell(mock, level);
    await page.until("document.body.innerText.includes('55 %')");
    assert.ok((await page.text()).includes(louder));
    assert.ok(mock.shown.has(id));
    assert.equal(await page.evaluate("document.activeElement === document.body"), true);
    await settle(page, 250);
    await audit(page, id);
    await page.until("document.body.innerText.trim() === ''");
    await settle(page);
    assert.deepEqual(last(mock), ["surfaces.close", id]);
    assert.deepEqual(page.problems, []);
    await page.close();
  });

  test(`${id}: stays hidden when the capability is not available`, async () => {
    for (const state of ["unavailable", "permission-required"]) {
      const mock = host({ capabilities: { ...everything, [write]: state } });
      const page = await open(id, mock);
      await settle(page);
      await tell(mock, level);
      await settle(page, 300);
      assert.equal((await page.text()).trim(), "", state);
      assert.equal(mock.shown.size, 0, state);
      await page.close();
    }
  });
}

test("the launcher changes a level and says so to its display", async () => {
  const mock = host();
  const page = await open("launcher", mock);
  await page.until("document.body.innerText.includes('Brighter')");
  await page.insert("louder");
  await page.until("document.querySelectorAll('[role=option]').length === 1");
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('input').value === ''");
  await settle(page);
  const sent = mock.requests.map(({ method }) => method);
  assert.ok(sent.includes("system.audio.set"));
  assert.ok(
    mock.requests.some((r) => r.method === "theme.channel.publish" && r.params.value === "volume"),
  );
  // A change that did not happen is not shown as one.
  mock.fail("system.brightness.set", { kind: "failure", message: "No." });
  const before = mock.requests.length;
  await page.insert("brighter");
  await page.until("document.querySelectorAll('[role=option]').length === 1");
  await page.key("Enter", { text: "\r" });
  await page.until("document.body.innerText.includes('did not work')");
  assert.ok(
    !mock.requests.slice(before).some(({ method }) => method === "theme.channel.publish"),
  );
  await page.close();
});

test("the calendar shows the month of the host's clock and is worked with keys", async () => {
  const mock = host({ context: { locale: "en-GB" } });
  const page = await open("calendar", mock);
  await page.until("document.querySelector('td[aria-current=date]')");
  await page.until("document.documentElement.lang === 'en-GB'");
  await page.until("document.querySelector('h2').innerText === 'December 2025'");
  assert.equal(await page.evaluate("document.querySelector('[aria-current=date]').innerText"), "23");
  // 1 December 2025 was a Monday, the first day of the week there.
  const row = (n) =>
    page.evaluate(`[...document.querySelectorAll('tbody tr')[${n}].cells].map((c) => c.innerText)`);
  assert.deepEqual(await row(0), ["1", "2", "3", "4", "5", "6", "7"]);
  assert.deepEqual(await names(page), ["Today", "Previous month", "Next month"]);
  await page.key("Tab");
  assert.equal(await focused(page), "Previous month", "there is nothing to go back to yet");
  await page.key("Tab");
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('h2').innerText === 'January 2026'");
  assert.equal(await page.evaluate("document.querySelector('td[aria-current=date]')"), null);
  await page.key("Tab");
  assert.equal(await focused(page), "Today");
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('h2').innerText === 'December 2025'");
  await page.key("Escape");
  await settle(page);
  assert.deepEqual(last(mock), ["surfaces.close", "calendar"]);
  assert.deepEqual(page.problems, []);
  await page.close();

  // It starts on Sunday where people count so.
  const other = await open("calendar", host({ context: { locale: "en-US" } }));
  await other.until("document.querySelector('th')?.innerText === 'Sun'");
  await other.close();
});

test("without the host's clock there is no made-up date", async () => {
  const page = await open("calendar", host({ readings: [] }));
  await page.until("document.body.innerText.includes('does not know the date')");
  assert.equal(await page.evaluate("document.querySelector('table')"), null);
  await page.close();
});

test("the panel opens the calendar when the system can show it", async () => {
  const mock = host();
  const page = await open("panel", mock);
  await page.until("[...document.querySelectorAll('button')].some((b) => b.querySelector('time'))");
  await page.evaluate("document.querySelector('button time').closest('button').click()");
  await settle(page);
  assert.ok(mock.shown.has("calendar"));
  await page.close();
});
