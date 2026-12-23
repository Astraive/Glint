'use strict';

// Host script, injected at document start. It gives the unmodified SPK-001
// page the `window.chrome.webview` object it expects, on top of the message
// handler that WebKitGTK and WKWebView share.
(() => {
  const native = window.webkit.messageHandlers.glint;
  const listeners = [];
  const webview = {
    postMessage: (message) => native.postMessage(String(message)),
    addEventListener: (type, listener) => {
      if (type === 'message') listeners.push(listener);
    },
  };
  Object.defineProperty(window, 'chrome', { value: Object.freeze({ webview }) });
  Object.defineProperty(window, 'glintSpikeDeliver', {
    value: (data) => listeners.forEach((listener) => listener({ data })),
  });
})();
