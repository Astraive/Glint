# Accessibility of the manager

A11Y-001. The manager has to be usable with the keyboard alone and with a screen
reader. A program checks the first part; the second also needs a person.

## Checked by CI

`apps/desktop/e2e/window.mjs`, step by step in the manager's real window (WebView2)
on a hosted Windows Server 2025, with a running core:

- axe-core finds nothing on any page, in the dark and the light scheme: Welcome,
  Home, Discover, Installed, Customize, the profile editor, Preview, Integrations,
  Developer and Settings; nor in the review of a file, the question before a theme is
  removed and the choice of a theme for a surface.
- Tab reaches every control there, each one shows its focus and is in view when it has
  it, and Tab stays inside an open question. The sections and the colour scheme are one
  stop each, with the arrow keys inside.
- Escape closes a question, changes nothing and gives the focus back to the button that
  opened it.
- With reduced motion in the system, no animation or transition runs, and the picture
  behind the pages stands still.
- At 720 x 480, which is 1440 x 960 at 200 %, nothing is cut off.

What axe-core cannot decide, such as text over the moving picture, it does not count as
a mistake. A person has to look at that.

## Not run: Narrator on Windows 11

Nobody has listened to the manager yet. With a core running and one theme installed:

1. Start Narrator (Ctrl+Win+Enter) and the manager. It should say the window's title,
   then the page's heading.
2. Go through the sidebar with the arrow keys. Each section should be said with its name,
   "tab", its place among eight and whether it is selected.
3. On Installed, press Tab to *Use*. The button's name should have the theme and its
   version in it.
4. Press *Remove*. The question's title and text should be read without another key.
   Press Escape: the focus should be back on *Remove*, and Narrator should say so.
5. Pin the theme. "… is pinned" should be said without moving the focus.
6. On Customize, open the editor and move the panel with the arrow keys. Its new place
   should be said after each press.
7. On Discover, type into the search field. The number of themes found should be said.
8. On Preview, go into the preview and leave it with F6. Narrator should say where it is
   both times.
9. In Windows, turn animation effects off and choose a contrast theme. The picture should
   be still, then gone, and every text and focus ring clear.

Write down the Windows build, the Narrator and WebView2 versions and what was said, as the
[test matrix](test-matrix.md#recording-environment-evidence-for-spikes) describes.
