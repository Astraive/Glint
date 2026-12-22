# Linux workspace IPC fixtures

The files in `sway/` and `niri/`, and the inline observations in
`../sway.rs` and `../niri.rs`, are original synthetic data written for
LNX-011 under the repository's [MIT license](../../../../LICENSE). No live
captures, user data, or upstream fixture files are included. The tests embed
these files at compile time and use no network or compositor.

- **Sway 1.11:** [IPC manual](https://github.com/swaywm/sway/blob/990b23c0e584114c3694447344d6bbf44b2d748f/sway/sway-ipc.7.scd),
  [version serialization](https://github.com/swaywm/sway/blob/990b23c0e584114c3694447344d6bbf44b2d748f/sway/ipc-json.c#L211-L224)
  and [workspace event and snapshot generation](https://github.com/swaywm/sway/blob/990b23c0e584114c3694447344d6bbf44b2d748f/sway/ipc-server.c).
  The test wraps the synthetic JSON in Sway's native-endian binary framing.
- **Niri 25.11:** [line framing, reply shapes, workspace types and events](https://github.com/niri-wm/niri/blob/b35bcae35b3f9665043c335e55ed5828af77db85/niri-ipc/src/lib.rs)
  and [version text generation](https://github.com/niri-wm/niri/blob/b35bcae35b3f9665043c335e55ed5828af77db85/src/utils/mod.rs#L82-L98).
  The fixture records are JSON Lines with an LF after every reply and event.
