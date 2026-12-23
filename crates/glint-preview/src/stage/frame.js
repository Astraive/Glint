// Runs in every theme page before the theme, in place of what a webview host
// injects. The theme cannot change what it keeps here.
(() => {
  const stage = window.parent;
  const send = stage.postMessage.bind(stage);
  const post = (message) => send(message, "ORIGIN");
  const glintStage = { postMessage: (text) => post({ text: String(text) }) };
  window.addEventListener(
    "message",
    (event) => {
      if (event.source !== stage || event.origin !== "ORIGIN") return;
      event.stopImmediatePropagation();
      if (event.data.ping !== undefined) post({ pong: event.data.ping });
      else window.glintReceive(event.data.text);
    },
    true,
  );
  window.addEventListener(
    "keydown",
    (event) => {
      // F6 always leads out of a theme, whatever it does with the keyboard.
      if (event.key === "F6") {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
      if (event.key === "F6" || event.key === "Escape") post({ key: event.key });
    },
    true,
  );
  SCRIPTS
})();
