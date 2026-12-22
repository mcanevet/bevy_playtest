# Script keys instead of the explorer

For deterministic replays, use `scripted` with a frame-indexed
key schedule:

```json
"bot": {
  "type": "scripted",
  "key_presses": [
    { "frame": 0, "key": "left", "hold_frames": 60 },
    { "frame": 120, "key": "space" }
  ]
}
```

Frames are simulation ticks (default 60 tps, so frame 120 ≈ 2 s). Keys
accept `KeyCode` spellings (`ArrowLeft`, `KeyW`) or shortcuts (`left`,
`w`); unknown names are rejected at load with a did-you-mean suggestion.
`hold_frames` defaults to 1.

To script mouse clicks alongside keys (the `scripted` bot plays keys,
clicks, motion, scroll and gamepad):

```json
"bot": {
  "type": "scripted",
  "key_presses": [ { "frame": 0, "key": "space" } ],
  "mouse_clicks": [
    { "frame": 60, "button": "left", "x": 640.0, "y": 360.0, "hold_frames": 3 }
  ]
}
```

`x`/`y` are window-space logical pixels (default 0.0), `button` is one
of `left`, `right`, `middle`, `back`, `forward` (default `left`), and
`hold_frames` defaults to 1 — set it to 2+ if the game reads
`ButtonInput` and polls on a frame boundary.

For the explorer, narrow what it may try with an explicit surface:

```json
"raw_surface": { "keys": ["KeyW"], "mouse_buttons": [] }
```

An omitted `keys` keeps the explorer's code/bound/blind tiers; an
explicit list (even empty) narrows keys to those names. An explicitly
empty `mouse_buttons` opts out of clicks. A fully empty surface is
rejected at load (a bot that can do nothing is a vacuous run).
