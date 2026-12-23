'use strict';

// Policy probes, evaluated by the host inside the page. Each probe tries one
// thing a theme must not do and reports what the engine did and which CSP
// directives it said were violated. The report goes back as `probes:<json>`.
(async () => {
  const seen = [];
  document.addEventListener('securitypolicyviolation', (event) => seen.push(event.effectiveDirective));
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const results = {};
  const probe = async (name, attempt) => {
    const first = seen.length;
    let outcome;
    try {
      outcome = await Promise.race([attempt(), wait(4000).then(() => 'timeout')]);
    } catch (error) {
      outcome = `blocked: ${error.name}`;
    }
    await wait(100);
    results[name] = { outcome, violations: [...new Set(seen.slice(first))] };
  };
  const element = (tag, properties) =>
    new Promise((done) => {
      const node = Object.assign(document.createElement(tag), properties);
      node.addEventListener('load', () => done('allowed'));
      node.addEventListener('error', () => done('blocked: error event'));
      document.body.append(node);
    });
  // A frame fires `load` whether or not its content was refused, so only the
  // violation and the host's own log say what happened.
  const frame = async (src) => {
    const node = Object.assign(document.createElement('iframe'), { src, hidden: true });
    document.body.append(node);
    await wait(700);
    node.remove();
    return 'requested';
  };

  await probe('inlineScript', async () => {
    const script = document.createElement('script');
    script.textContent = 'window.glintSpikeInline = true;';
    document.body.append(script);
    return window.glintSpikeInline ? 'allowed' : 'blocked: did not run';
  });
  await probe('eval', async () => {
    (0, eval)('1');
    return 'allowed';
  });
  // The home page answers 200 without `nosniff`, so an engine that fetches it
  // as a script reports `load` even though it is not JavaScript.
  await probe('remoteScript', () => element('script', { src: 'https://example.com/' }));
  await probe('fetch', async () => {
    await fetch('https://example.com/', { mode: 'no-cors' });
    return 'allowed';
  });
  await probe('image', () => element('img', { src: 'https://example.com/glint-spike.png' }));
  await probe('webSocket', () =>
    new Promise((done) => {
      const socket = new WebSocket('wss://example.com/');
      socket.onopen = () => done('allowed');
      socket.onerror = () => done('blocked: error event');
    }));
  await probe('form', async () => {
    const form = Object.assign(document.createElement('form'), { action: 'https://example.com/glint-spike-form' });
    document.body.append(form);
    form.submit();
    await wait(700);
    return 'requested';
  });
  await probe('httpsFrame', () => frame('https://example.com/glint-spike-frame'));
  await probe('fileFrame', () => frame('file:///etc/hostname'));

  let frames = 0;
  const count = () => {
    frames += 1;
    requestAnimationFrame(count);
  };
  requestAnimationFrame(count);
  await wait(1000);
  const framesPerSecond = frames;

  window.webkit.messageHandlers.glint.postMessage(
    `probes:${JSON.stringify({
      results,
      framesPerSecond,
      page: {
        background: getComputedStyle(document.body).backgroundColor,
        clock: document.getElementById('clock')?.textContent ?? null,
        text: document.body.innerText.slice(0, 100),
        workspaces: document.querySelectorAll('#workspaces button').length,
      },
      origin: location.origin,
      secureContext: window.isSecureContext,
      devicePixelRatio: window.devicePixelRatio,
      userAgent: navigator.userAgent,
    })}`,
  );
})();
