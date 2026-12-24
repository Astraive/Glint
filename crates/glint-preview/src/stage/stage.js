// The stage of a preview: draws the monitors, holds one sandboxed frame per
// surface and carries texts between the frames and the preview's engine. It
// decides nothing about them; who a text is from follows from the frame that
// sent it.

const embedded = location.hash === "#embedded";
document.body.classList.toggle("embedded", embedded);

/** A frame may leave this many texts waiting; more are dropped, and counted. */
const MAX_WAITING = 256;
/** A page that is there but does not answer for this long has stopped working. */
const PATIENCE = 6000;
/** The same for one that never finished loading. */
const LOADING = 20000;
const WATCH = 1000;

const $ = (id) => document.getElementById(id);
const post = (path, body) =>
  fetch(path, { method: "POST", body: JSON.stringify(body) }).catch(() => {});

function node(tag, text = "", properties = {}) {
  const made = Object.assign(document.createElement(tag), properties);
  if (text) made.textContent = text;
  return made;
}

/** By the engine's number: what is known about each frame. */
const frames = new Map();
let state = null;

function make(frame) {
  const element = node("iframe", "", { title: frame.surface });
  // Its own origin, scripts, and nothing else: no window, no download, no
  // dialog, no form and no way to move the stage.
  element.setAttribute("sandbox", "allow-scripts allow-same-origin");
  element.setAttribute("referrerpolicy", "no-referrer");
  const url = new URL(frame.url);
  const known = { element, origin: url.origin, waiting: 0, dropped: 0, asked: performance.now(), loaded: false, dead: false };
  element.addEventListener("load", () => {
    known.loaded = true;
    known.asked = null;
  });
  element.src = url.href;
  frames.set(frame.id, known);
  return element;
}

const place = (element, { x, y, width, height }) =>
  Object.assign(element.style, { left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` });

function fit() {
  for (const view of document.querySelectorAll(".view")) {
    const desktop = view.firstElementChild;
    const [width, height] = [desktop.offsetWidth, desktop.offsetHeight];
    const scale = Math.min(view.clientWidth / width, view.clientHeight / height);
    const left = (view.clientWidth - width * scale) / 2;
    const top = (view.clientHeight - height * scale) / 2;
    desktop.style.transform = `translate(${left}px, ${top}px) scale(${scale})`;
  }
}

function drawDesktop(index) {
  const figure = node("figure");
  const view = node("div", "", { className: "view" });
  const desktop = node("div", "", { className: "desktop" });
  // A click beside every surface, as on a desktop.
  desktop.addEventListener("pointerdown", () => post("dismiss", { desktop: index, trigger: "outside-click" }));
  view.append(desktop);
  figure.append(node("figcaption"), view);
  return figure;
}

function render(next) {
  const monitors = JSON.stringify(next.monitors);
  if (state === null || JSON.stringify(state.monitors) !== monitors || state.desktops.length !== next.desktops.length) {
    frames.clear();
    $("desktops").replaceChildren(...next.desktops.map((_, index) => drawDesktop(index)));
    for (const desktop of document.querySelectorAll(".desktop")) {
      for (const monitor of next.monitors) {
        const element = node("div", "", { className: "monitor" });
        element.append(node("span", monitor.text));
        place(element, monitor);
        desktop.append(element);
      }
      place(desktop, {
        x: 0,
        y: 0,
        width: Math.max(...next.monitors.map((m) => m.x + m.width)),
        height: Math.max(...next.monitors.map((m) => m.y + m.height)),
      });
    }
  }
  state = next;

  const wanted = new Set();
  next.desktops.forEach((desktop, index) => {
    const figure = $("desktops").children[index];
    figure.firstElementChild.textContent = `${desktop.title}${desktop.safeMode ? ", replaced by the default theme (safe mode)" : ""}`;
    for (const frame of desktop.frames) {
      if (frame.closed) continue;
      wanted.add(frame.id);
      const isNew = !frames.has(frame.id);
      const element = isNew ? make(frame) : frames.get(frame.id).element;
      place(element, frame);
      element.style.zIndex = frame.layer;
      element.style.visibility = frame.shown ? "visible" : "hidden";
      // One that goes gives the keyboard back, or the keys would go on into a page
      // that nobody sees.
      if (!frame.shown && document.activeElement === element) element.blur();
      // Moving a frame in the document would load it again.
      if (isNew) figure.querySelector(".desktop").append(element);
      const known = frames.get(frame.id);
      // Somebody asked for it, so it gets the keyboard, as a launcher does.
      if (!isNew && frame.shown && !known.shown && frame.dismissible) element.focus();
      known.shown = frame.shown;
    }
  });
  for (const [id, { element }] of frames) {
    if (wanted.has(id)) continue;
    element.remove();
    frames.delete(id);
  }
  fit();
  if (!embedded) controls(next);
}

/** Replaces a list only when it says something else, so the focus stays. */
function list(element, items, empty) {
  const key = JSON.stringify(items.map(({ key }) => key));
  if (element.dataset.key === key) return;
  element.dataset.key = key;
  element.replaceChildren(...(items.length ? items.map(({ make }) => make()) : [node("li", empty)]));
}

function controls(next) {
  $("disclaimer").textContent = next.disclaimer;
  const problem = next.problem;
  $("problem").hidden = problem === null;
  $("problem").textContent = problem ? `${problem.message} (${problem.code}${problem.pointer ? ` at ${problem.pointer}` : ""})` : "";
  if ($("platform").length === 0) {
    $("platform").append(...next.platforms.map(({ id, name }) => node("option", name, { value: id })));
  }
  $("platform").value = next.platform;
  $("simulate").checked = next.simulate;
  $("motion").checked = next.needs.motion;
  $("contrast").checked = next.needs.contrast;
  $("text").value = next.needs.text;
  const several = next.desktops.length > 1;
  const named = (desktop, text) => (several ? `${text} (${desktop.title})` : text);
  list(
    $("surfaces"),
    next.desktops.flatMap((desktop, index) => [
      ...[...new Map(desktop.frames.map((frame) => [frame.surface, frame])).values()].map((frame) => ({
        key: [index, frame.surface, frame.shown, frame.closed],
        make: () => {
          const item = node("li", named(desktop, frame.surface));
          const button = node("button", frame.shown ? "Hide" : "Show", { type: "button" });
          button.setAttribute("aria-label", `${button.textContent} ${frame.surface}`);
          button.addEventListener("click", () => post("toggle", { desktop: index, surface: frame.surface }));
          item.append(button);
          return item;
        },
      })),
      ...desktop.disabled.map(({ surface, reason }) => ({
        key: [index, surface, reason],
        make: () => {
          const item = node("li", named(desktop, surface));
          item.append(node("em", "Disabled"), node("span", reason));
          return item;
        },
      })),
    ]),
    "The theme has no surface.",
  );
  const texts = (items) => items.map((text) => ({ key: text, make: () => node("li", text) }));
  list($("warnings"), texts(next.desktops.flatMap((desktop) => desktop.warnings.map((text) => named(desktop, text)))), "Nothing.");
  list(
    $("refused"),
    texts([...next.notes, ...next.refused.map(({ reason, what, count }) => `${what}: ${reason}, ${count} times`)]),
    "Nothing.",
  );
}

addEventListener("message", ({ source, origin, data }) => {
  const found = [...frames].find(([, frame]) => frame.element.contentWindow === source);
  if (!found || found[1].origin !== origin || typeof data !== "object" || data === null) return;
  const [id, frame] = found;
  if (data.pong !== undefined) {
    frame.asked = null;
  } else if (data.key === "F6") {
    // The theme can post this by itself. It counts from the person's keyboard
    // only, or a theme could bring Glint in front of whatever they are doing.
    if (document.hasFocus() && document.activeElement === frame.element) leave();
  } else if (data.key === "Escape") {
    escape(frame);
  } else if (typeof data.text === "string") {
    // A flood costs the frame its own texts and nobody else anything.
    if (frame.waiting >= MAX_WAITING) {
      frame.dropped += 1;
      return;
    }
    frame.waiting += 1;
    void post("message", { frame: id, text: data.text }).then(() => {
      frame.waiting -= 1;
    });
  }
});

function escape(frame) {
  const index = [...document.querySelectorAll(".desktop")].findIndex((desktop) => !frame || desktop.contains(frame.element));
  if (index >= 0) void post("dismiss", { desktop: index, trigger: "escape" });
}

/** Out of the theme: to the controls, here or in the window around this one. */
function leave() {
  // The window refuses to go there and takes the focus back.
  if (embedded) location.href = "leave";
  else $("platform").focus();
}

addEventListener("keydown", (event) => {
  if (event.key === "F6") {
    event.preventDefault();
    leave();
  } else if (event.key === "Escape") {
    escape(null);
  }
});

// A page in an endless loop answers nothing, and its engine tells nobody.
let watched = performance.now();
setInterval(() => {
  const now = performance.now();
  // Behind another window, or after sleep, timers of every page stand still.
  const late = now - watched > 3 * WATCH || document.hidden;
  watched = now;
  for (const [id, frame] of frames) {
    if (frame.dropped > 0) void post("dropped", frame.dropped);
    frame.dropped = 0;
    if (late) {
      frame.asked &&= now;
    } else if (frame.asked === null) {
      frame.asked = now;
      frame.element.contentWindow?.postMessage({ ping: 1 }, frame.origin);
    } else if (!frame.dead && now - frame.asked > (frame.loaded ? PATIENCE : LOADING)) {
      frame.dead = true;
      void post("crash", { frame: id });
    }
  }
}, WATCH);

$("platform").addEventListener("change", ({ target }) => post("platform", target.value));
$("simulate").addEventListener("change", ({ target }) => post("simulate", target.checked));
const needs = () => post("needs", { motion: $("motion").checked, contrast: $("contrast").checked, text: Number($("text").value) });
for (const id of ["motion", "contrast", "text"]) $(id).addEventListener("change", needs);
$("step").addEventListener("click", () => post("step", null));
addEventListener("resize", fit);

const wishes = new URLSearchParams();
if (matchMedia("(prefers-reduced-motion: reduce)").matches) wishes.set("motion", "reduce");
if (matchMedia("(prefers-contrast: more)").matches) wishes.set("contrast", "more");
if (matchMedia("(prefers-color-scheme: light)").matches) wishes.set("scheme", "light");
const events = new EventSource(`events?${wishes}`);
events.addEventListener("state", ({ data }) => render(JSON.parse(data)));
events.addEventListener("frame", ({ data }) => {
  const { frame, text } = JSON.parse(data);
  const known = frames.get(frame);
  known?.element.contentWindow?.postMessage({ text }, known.origin);
});
function over(text) {
  $("over").textContent = text;
  $("over").hidden = false;
}
events.addEventListener("taken", () => {
  events.close();
  over("This preview is open in another window now.");
});
events.addEventListener("error", () => {
  if (events.readyState !== EventSource.OPEN) over("The preview has ended.");
});
events.addEventListener("open", () => {
  $("over").hidden = true;
});
