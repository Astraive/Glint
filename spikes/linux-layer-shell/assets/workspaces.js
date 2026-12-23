'use strict';

// Host script, injected at document end. The SPK-001 page has no workspace
// list and the control center is not part of these spikes, so replace the note
// with a list that the host fills and hide the control-center button.
(() => {
  const note = document.querySelector('.note');
  if (!note) return;
  document.getElementById('cc-toggle').hidden = true;
  const nav = document.createElement('nav');
  nav.id = 'workspaces';
  nav.setAttribute('aria-label', 'Workspaces');
  nav.style.display = 'flex';
  nav.style.gap = '6px';
  note.replaceWith(nav);
  window.chrome.webview.addEventListener('message', (event) => {
    if (!event.data.startsWith('workspaces:')) return;
    nav.replaceChildren(
      ...JSON.parse(event.data.slice('workspaces:'.length)).map(({ name, focused }) => {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = name;
        if (focused) {
          button.setAttribute('aria-current', 'true');
          button.style.background = 'var(--accent)';
          button.style.color = '#0b1020';
        }
        return button;
      }),
    );
  });
})();
