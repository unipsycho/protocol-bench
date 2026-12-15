# Dashboard write-back (control widgets) — shelved plan

**Status: not planned.** Dashboards are display only (see `docs/dashboard-plan.md`, "Display
only"). This is the write-back design that was taken out of the dashboard plan in commit
`728046e`, kept here for reference in case customers ask for control from a browser.

## Why it is shelved

- Controlling plant equipment from a browser turns the dashboard into an operator control screen (HMI),
  with the liability and comparisons (Ignition, FactoryTalk) that come with it.
- It needs real authentication. Plain HTTP sends passwords across the LAN in clear, so it depends
  on TLS (see the remote UI plan), and two shared passwords grow into named users, resets and
  directory login.
- Writes to devices are already possible through the hub wiring, which the user sets up on
  purpose. Browser control adds risk more than capability.

Before reviving it: several customers asking for it, TLS in place, and a decision on the user model.

## The design as it was

It was generic across protocols: the browser only ever writes to hub points, and the hub routes
them to whatever the user wired (Modbus register, OPC UA node, MQTT topic, …).

**Wiring.** A dashboard connection has both kinds of binds on the hub: **Output** binds (what tiles display) and **Input** binds (what the browser may write). An Input bind on the dashboard connection is the *only* thing a browser can ever write; the hub then routes that point wherever the user wired it (e.g. to a Modbus output). Nothing writable exists unless the user added the bind. A control tile has a **write target** (an Input bind) and an optional **feedback point** (an Output bind), the usual HMI split between command and status.

**Control widgets.**

| Widget | Sends |
| --- | --- |
| Toggle / switch | on / off values (configurable, e.g. `1` / `0`, `true` / `false`) |
| Button | a value on press; optional "return to" value after N ms (momentary / pulse) |
| Setpoint | number entry with ± step, clamped to min / max, explicit Send |
| Slider | number in range, sends on release (or throttled while dragging, opt-in) |
| Selector | one value from a labelled list (`0 = Auto`, `1 = Manual`) |
| Text entry | a string, optional max length |

**Protocol.** Browser → pack: `{"t":"set","id":17,"point":"pump_cmd","value":1}`. Pack → that browser: `{"t":"ack","id":17,"ok":true}` or `{"t":"ack","id":17,"ok":false,"err":"out of range 0–100"}`. An ack means "accepted into the point store", not "the device did it". The tile shows **pending** after sending and settles when the feedback point equals the commanded value, or shows **failed to confirm** after a timeout (default 3 s); with no feedback point it shows "sent" briefly. Display always comes from the feedback value, never a local echo, so every browser shows the same truth.

**Authority and safety (all enforced in the pack, never trusted from the page).**

- Three levels: **view**, **operate** (may write), **design** (may edit layouts). Connection fields `allow_write` and `allow_edit` (both default off on LAN hosts; loopback defaults on). Optional `operate_password` and `design_password`; login is `POST /api/login` → session cookie, which the WS and REST both check. Plain HTTP means passwords cross the LAN in clear, so the panel says so; TLS (rustls is already in the tree) is a later option.
- The pack re-validates every `set`: the target is a real Input bind of *this* connection, the value type matches, numbers are clamped / rejected against the bind's min / max / allowed list (taken from the bind config, not from the tile), and per-client rate limit (default 10 sets/s) applies. Tile settings in the layout are presentation only.
- **Confirm** option per control ("Are you sure?" dialog) and **hold-to-press** option for buttons (press and hold 1 s), for things like ESD or start / stop.
- **Interlock**: optional `enable when` expression per control, evaluated in the browser with `pb-expr` (compiled to wasm too) over the live points, e.g. `mode == 1 && estop == 0`; a disabled control shows why. The pack evaluates the same expression before accepting, so a modified page can't bypass it.
- A control is disabled (greyed, "no data") while its feedback point is BAD or stale: you can't command what you can't see. Controls are inert while the page is in Edit mode.
- **Audit**: every set is logged via the host log (time, client address, role, point, old → new, accepted / rejected) and the Dashboard panel in Protocol Bench shows a "Recent writes" list from `detail_json`.
- Several browsers at once: last write wins; all see the result through the feedback value.

**Phase (was phase 5 of the dashboard plan).** Protocol + pack validation, toggle / button /
setpoint / slider / selector / text, pending / confirm logic, interlock expressions, roles +
passwords, audit list, demo wired back to a device.

**Risks noted at the time.**

- Unauthenticated access on a LAN: LAN hosts default to read-only until passwords are set.
- Writing to plant equipment: the pack-side validation, interlocks and audit are the point of the
  design; control widgets ship last and are off by default.

**Demo beat that went with it** (`docs/marketing-demos.md`, clip 3): a line run toggle with a
confirm dialog, or a conveyor speed setpoint → Send; the tile shows pending, then settles when the
PLC's feedback matches. "Controls write back to the line, and only show done when the device
confirms it."
