// THM-006: the dock, the workspace switcher and the power menu.
import assert from "node:assert/strict";
import { test } from "node:test";
import { audit, everything, focused, host, manifest, names, open, settle } from "./host.mjs";

test("the dock opens what the system can show, and leaves the system's bar alone", async () => {
  const mock = host();
  const page = await open("dock", mock);
  await page.until("document.querySelectorAll('button').length === 5");
  assert.deepEqual(await names(page), [
    "Launcher",
    "Control center",
    "Calendar",
    "Workspaces",
    "Power",
  ]);
  assert.ok((await page.text()).includes("2 of 4"));
  for (let press = 0; press < 5; press++) await page.key("Tab");
  assert.equal(await focused(page), "Power");
  await page.key("Enter", { text: "\r" });
  await settle(page);
  assert.ok(mock.shown.has("power-menu"));

  mock.setCapability("surface.calendar", "unavailable");
  mock.setCapability("desktop.workspaces.read", "unavailable");
  await page.until("document.querySelectorAll('button').length === 3");
  assert.deepEqual(await names(page), ["Launcher", "Control center", "Power"]);
  assert.deepEqual(page.problems, []);
  await page.close();

  // It floats and takes no space from the work area, and the theme asks for
  // nothing that could hide the taskbar.
  const { placement, behavior } = manifest.surfaces.dock;
  assert.equal(placement.kind, undefined, "the catalog's default: floating");
  assert.equal(behavior?.reserveWorkArea, undefined);
  assert.ok(!manifest.optionalCapabilities.some((id) => id.startsWith("native.")));
});

test("the workspace switcher is worked with the arrow keys", async () => {
  const mock = host();
  const page = await open("workspace-switcher", mock);
  await page.until("document.querySelectorAll('button').length === 4");
  assert.equal(await focused(page), "Workspace 2");
  await page.key("ArrowRight");
  assert.equal(await focused(page), "Workspace 3");
  await page.key("End");
  await page.key("ArrowRight");
  assert.equal(await focused(page), "Workspace 1");
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('[aria-current=true]')?.innerText === '1'");
  await settle(page);
  assert.deepEqual(mock.requests.at(-1).params, { id: "workspace-switcher" });
  assert.equal(mock.requests.at(-1).method, "surfaces.close");

  mock.setCapability("desktop.workspaces.switch", "read-only");
  await page.until("document.querySelector('button').disabled");
  await page.until("document.body.innerText.includes('not changed')");
  await page.key("Escape");
  await settle(page);
  assert.equal(mock.requests.at(-1).method, "surfaces.close");
  assert.deepEqual(page.problems, []);
  await page.close();
});

test("without workspaces the switcher shows nothing and gives the keyboard back", async () => {
  for (const state of ["unavailable", "permission-required"]) {
    const capabilities = { ...everything, "desktop.workspaces.read": state };
    const mock = host({ capabilities });
    const page = await open("workspace-switcher", mock);
    await settle(page, 300);
    assert.equal((await page.text()).trim(), "");
    assert.equal(await page.evaluate("document.querySelector('[role=dialog]')"), null);
    assert.equal(mock.requests.at(-1).method, "surfaces.close");
    await page.close();
  }
});

test("every power action is asked about first, and Enter alone does not confirm", async () => {
  for (const [title, question, done] of [
    ["Sleep", "Put the computer to sleep?", "sleep"],
    ["Restart", "Restart the computer?", "restart"],
    ["Shut down", "Shut the computer down?", "shut-down"],
  ]) {
    const mock = host();
    const page = await open("power-menu", mock);
    await page.until("document.querySelectorAll('button').length === 3");
    assert.deepEqual(await names(page), ["Sleep", "Restart", "Shut down"]);
    assert.equal(await focused(page), "Sleep");
    const press = async (name) => {
      while ((await focused(page)) !== name) await page.key("Tab");
      await page.key("Enter", { text: "\r" });
    };
    await press(title);
    await page.until(`document.querySelector('h1').innerText === ${JSON.stringify(question)}`);
    assert.deepEqual(mock.power, []);
    assert.equal(await focused(page), "Cancel");
    // The focus is in a dialog that says what is asked and what can be lost.
    const dialog = "document.activeElement.closest('[role=dialog]')";
    assert.equal(await page.evaluate(`${dialog}.ariaLabel`), question);
    const said = await page.evaluate(
      `document.getElementById(${dialog}.getAttribute("aria-describedby")).innerText`,
    );
    assert.match(said, title === "Sleep" ? /Downloads and calls stop/ : /can be lost/);
    await audit(page, title);
    await page.key("Enter", { text: "\r" });
    await page.until("document.querySelector('h1').innerText === 'Power'");
    assert.deepEqual(mock.power, [], "cancelled");
    assert.equal(await focused(page), title, "back where it was asked");

    await press(title);
    await page.until("document.querySelector('.confirm')");
    // A refusal is said, and never looks like it worked.
    const method = title === "Sleep" ? "system.power.sleep" : "system.power.shutdown";
    mock.fail(method, { kind: "failure", message: "No." });
    await press(title);
    await page.until("document.body.innerText.includes('did not happen')");
    assert.deepEqual(mock.power, []);
    mock.fail(method);
    await press(title);
    await settle(page);
    assert.deepEqual(mock.power, [done]);
    assert.equal(mock.requests.at(-1).method, "surfaces.close");
    assert.deepEqual(page.problems, []);
    await page.close();
  }
});

test("the power menu has only what the computer offers and the user allowed", async () => {
  const mock = host({ capabilities: { ...everything, "system.power.shutdown": "unavailable" } });
  const page = await open("power-menu", mock);
  await page.until("document.querySelectorAll('button').length === 1");
  assert.deepEqual(await names(page), ["Sleep"]);
  // Taken back while the question is open: the question goes, too.
  await page.key("Enter", { text: "\r" });
  await page.until("document.querySelector('.confirm')");
  mock.setCapability("system.power.sleep", "permission-required");
  await page.until("document.body.innerText.includes('have not allowed')");
  assert.deepEqual(await names(page), []);
  assert.deepEqual(mock.power, []);
  await page.key("Escape");
  await settle(page);
  assert.equal(mock.requests.at(-1).method, "surfaces.close");
  await page.close();
});
