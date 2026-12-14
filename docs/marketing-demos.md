# Protocol Bench: marketing demos and recording scripts

Status: draft, 2026-12-10. Same format as Modbus Bench's `demo/SCRIPTS.md`, so the two products' videos
look and cut alike. Record each clip as its own OpenScreen take; edit afterwards.

Tagline: **Your protocol hub for every stream.**

## Recorded takes (2026-12-13)

All five clips are recorded, edited in OpenScreen (callouts, trims, a few manual zooms) and exported
as 1920×1080 60 fps MP4 with no voiceover yet. They were re-exported without OpenScreen's drawn cursor
overlay (`cursor.show` off): the cursor captured in the recording is the only one on screen. Media is gitignored and stays on Mike's machine:

| File (`demo/out/`) | Length | OpenScreen project |
|---|---|---|
| `clip1-zero-to-converter.mp4` | 0:39 | `proj_45128e82-…` |
| `clip2-frac-spread.mp4` | 0:59 | `proj_c62336a3-…` |
| `clip3-live-dashboard.mp4` | 1:06 | `proj_9de7c0cc-…` |
| `clip4-opcua-both-ways.mp4` | 1:04 | `proj_608c0059-…` |
| `clip5-mcp-closer.mp4` | 0:35 | `proj_a07b2ce1-…` |
| `overview-all-clips.mp4` | 4:22 | the five clips back to back |

Raw takes, pointer tracks and project ids are in `demo/takes/` (`*.mp4`, `*.json`,
`*.project.json`), so any clip can be re-cut to the voiceover in OpenScreen. Screen capture was
gpu-screen-recorder with the pointer track fed to OpenScreen, because OpenScreen's own recorder
fails on this machine (no cursor metadata).

What the takes show, where it differs from the scripts below:

- **Clip 1** starts from the empty Pump skid project, then **File → New from template → Modbus
  loopback**, adds a Vibration generator signal, shows the read-back register map and opens the
  dashboard (Add all 10 points). The from-scratch hub build (open question 1) is not in it.
- **Clip 2** includes the CAN J1939 beat (`vcan0` up, CAN enabled in the project), plus WITS to the
  data van with one peer, the LAS stage log, the Points and Traffic panels and the Data Van dashboard.
- **Clip 3** has no write-back beat: dashboard control widgets are not built yet (phase 5 of
  `docs/dashboard-plan.md`). It shows the Line OEE and Drives dashboards, editing a tile into a gauge
  with a range, drag-to-swap, the Midnight theme and kiosk mode.
- **Clip 4** uses a small scratch web HMI page (WebSocket in and out of the hub) for the "Start
  pump 2" button; it is not part of the product. The CROB beat is shown in the Pump commands node's
  inspector, the end beat on the Operations dashboard.
- **Clip 5** is real MCP calls against the service (`get_status`, `add_connection`,
  `set_project_section` for MQTT and hubs, `start_hubs`, `list_points`, `read_point`), printed in a
  terminal floating over the app while the app redraws on its own. It is a scripted agent session,
  not a recorded Claude Code chat; swap in a real one later if wanted.
- No 9:16 shorts: dropped (2026-12-13), Mike won't use them.
- The gaps the takes showed are fixed since: an open dashboard now reloads layout changes made in
  another browser or on disk, and the Traffic panel lists LAS, file follow, SNMP and HTTP links.

## What the videos have to say

One sentence: *one always-on service moves values between every industrial and oilfield protocol you
have, shows them live, and replaces the stack of gateways and single-protocol servers.*

The four points every clip supports. They say what Protocol Bench includes; the videos name no prices,
tiers or competitors:

1. **Any protocol in, any protocol out.** Modbus, DNP3, CAN J1939, WITS, LAS, Sparkplug B, MQTT,
   OPC UA, HTTP, SNMP, WebSocket, serial/TCP, CSV follow, all in one box, wired together in one hub.
2. **Oilfield as a first-class citizen.** WITS in and out and live LAS 2.0 logs are built in, next to
   the plant protocols, not an add-on.
3. **See it, not just route it.** Live points, a hub diagram that shows what goes where, a browser
   dashboard built in, a data logger with history. No Node-RED flows to maintain.
4. **Linux and Windows, always-on service.** The service keeps running without the app open; the app,
   a browser or an AI agent over MCP can all set it up.

Audience: integration engineers, OEM/skid builders, frac and wellsite data people, technicians who
today keep a serial terminal, a Modbus master and an MQTT client open at the same time.

## The clips

Four highlight clips and a short closer. Together about 4–5 minutes; each also stands alone.

| # | Clip | Edited length | Project | Field devices |
|---|------|---------------|---------|---------------|
| 1 | Zero to converter: no hardware needed | ~50 s | new project, then `templates/modbus-loopback.json` | none (Generator) |
| 2 | A whole frac spread on one screen | ~60 s | `docs/dashboard-screenshots/projects/frac-spread.json` | `pb-sim frac` |
| 3 | A live dashboard in your browser, built in | ~50 s | `docs/dashboard-screenshots/projects/bottling-line.json` | `pb-sim bottling` |
| 4 | Feed the SCADA you already have (OPC UA, both ways) | ~50 s | `docs/dashboard-screenshots/projects/water-lift-station.json` | `pb-sim water` |
| 5 | Closer: let an AI agent set it up | ~30 s | any of the above | same |

Overview order: 1 → 2 → 3 → 4 → 5. No 9:16 shorts.

---

## Before you record (once)

1. Release build, packs refreshed: `scripts/dev.sh --release --no-ui` once, then start the UI normally.
   (Do the recording on the real install if the packaged build is current; it looks like what a
   customer gets.)
2. Copy the three projects from `docs/dashboard-screenshots/projects/` somewhere tidy (e.g.
   `~/Demos/`) and open each once, so they are in **File → Open recent**. These copies carry the
   dashboard layouts from `docs/dashboard-screenshots/layouts/`; check each dashboard opens with its
   tiles before recording.
3. Field devices: `cargo run --release -p pb-sim -- all` in a terminal that stays **off camera**.
   Each project's hub needs its own sim running (frac, bottling, water).
4. Window: one size for every clip (1920×1080), one theme for the app (dark reads best on video),
   a tidy dock layout: hub diagram large, Points and Traffic beside it. Save it, so **View → Reset
   layout** isn't needed between takes.
5. Browser for clips 3 and 4: a clean profile, no bookmarks bar, zoom 100 %, same window size.
6. Do-not-disturb on. Close anything that could pop a notification.
7. OpenScreen: record the **Protocol Bench window** (or the browser window for browser beats), cursor
   capture on, so the editor's click-zooms work. For beats that switch between app and browser,
   record the whole display instead and crop in edit.
8. Dry-run each clip once without recording. Button labels in the scripts below are from the code
   and docs; if a label on screen differs, follow the screen and tell me, and I'll fix the script.

Pace: move the mouse deliberately, pause about 1 s on anything the viewer should read, stay silent.
Callouts and captions go in during editing. **Voiceover: Mike.** The Voiceover column is the narration
script: record it afterwards as one take per clip, at a calm pace, and I'll cut the video to it. A beat
marked "—" has no line; let the picture carry it.

---

## Clip 1: Zero to converter, no hardware needed

**Message:** you don't need devices or a gateway to start. In under a minute, made-up but realistic
data is on a Modbus server, on MQTT and in a browser.

| Do | On screen (callout) | Voiceover |
|----|---------------------|-----------|
| **File → New project…**, name "Pump skid". Empty hub diagram | "An empty project" | "Protocol Bench starts empty. No devices, no gateway." |
| Add a **Modbus server** hub. Add a **Generator** input node: tank level (drift), pump running (on/off cycle), discharge pressure (random walk) | "Generator: realistic signals, no hardware" | "A generator makes realistic process data: levels that drift, pumps that cycle, pressure that wanders." |
| Points panel: the three points appear and start moving, quality good | "Live points" | "Every value lands in one point list, live." |
| Add an **MQTT** output (embedded broker), publish the three points | "Same values, now on MQTT" | "Send the same values out over MQTT..." |
| Cut: open `templates/modbus-loopback.json` (finished version). Pan the hub diagram: Generator → Modbus hub on `:1503` → Modbus client reads it back → dashboard | "Modbus server · register map · read-back" | "...or serve them as a Modbus register map, with scaling and float word order handled for you." |
| Click the dashboard node → open in browser (`localhost:8781`). Tiles moving | "And a dashboard, in the browser" | "And there's a dashboard. No extra software." |

End beat: hold 2 s on the hub diagram with values moving on the edges.

Edit note: the from-scratch part only needs to look fast. Cut hard; keep only the moments where a
node appears and where values start moving.

## Clip 2: A whole frac spread on one screen

**Message:** the oilfield mix (Modbus pumps, a DNP3 wellhead RTU, a WITS feed, CAN engines) in one
hub, out to the data van as WITS, to a LAS log, and to the UNS. Nobody else does WITS and LAS in the
same box as everything else.

| Do | On screen (callout) | Voiceover |
|----|---------------------|-----------|
| **Open recent → Frac spread.** Slowly pan the hub diagram left to right | "4 frac pumps + blender · Modbus TCP" / "Wellhead RTU · DNP3" / "Pressure-pumping feed · WITS" | "This is a frac spread. Four pumps and a blender on Modbus, the wellhead RTU on DNP3, the pumping vendor's WITS feed." |
| Start the hub. The status chips go green; values start flowing on the edges | "One hub, every protocol" | "One hub takes all of it." |
| Points panel: filter "pump1". Discharge psi, rate, engine rpm, gear, temps moving | "Scaled, typed, with units" | "Every register comes in scaled, typed and labelled." |
| Pan the right side of the diagram: WITS out to the data van, MQTT `frac/#`, stage LAS log, dashboard | "Out: WITS to the data van · LAS · MQTT UNS · dashboard" | "And it all goes back out: WITS to the data van, a stage LAS log, MQTT topics for the office." |
| WITS panel: the data-van connection, records going out, the "seen on the wire" view | "WITS level 0, built in" | "WITS is built in, not a four-thousand-dollar add-on." |
| LAS panel: stage log, rows counting up (optional: cut to the file opened in a LAS viewer) | "LAS 2.0, written live" | — |
| Traffic panel: pause, click a row | "Every message, decoded" | "And you can see every message on every link." |

End beat: the dashboard (`frac-main`) in the browser, full screen, numbers moving. Hold 2 s.

Optional beat if `vcan0` is set up: enable the CAN connection, show the J1939 engine values join.
Callout "CAN J1939, no adapter for testing".

## Clip 3: A live dashboard in your browser, built in

**Message:** any point you've routed can be on a wall screen in a minute: gauges, charts with
history, controls that write back, with permissions and confirmations.

| Do | On screen (callout) | Voiceover |
|----|---------------------|-----------|
| **Open recent → Bottling line**, hub running. Click the dashboard output node → open in browser | "Built-in web dashboard" | "Every Protocol Bench project can host its own web dashboard." |
| The line dashboard (`bot-main`): bottles per minute, good/reject counts, filler temperature chart | "Live, from the hub" | "These are the line's PLC, its drives and the energy meter, live." |
| Switch to `bot-drives` from the dashboard bar | "Several dashboards per project" | — |
| Page **Edit** on. Add a tile: Gauge, point "Motor current", set min/max and a warning zone. Drag it, resize it, drop it on another tile to split | "Drag, resize, snap. No code" | "Building a screen is drag, resize, done." |
| Edit off. A chart tile: scroll back in time | "History from the built-in data logger" | "Charts come with history from the built-in data logger." |
| Switch the dashboard theme (theme picker) | "Themes" | — |
| Control tile: line run toggle (confirm dialog) or conveyor speed setpoint → Send. Tile shows **pending**, then settles when the PLC's feedback matches | "Write back: confirmed by the device, not the page" | "Controls write back to the line, and only show done when the device confirms it." |
| Open the same dashboard with `?kiosk` | "Kiosk mode for a wall screen" | "Put it on a wall screen with kiosk mode." |

End beat: kiosk view, numbers moving. Hold 2 s.

Before recording: check which control widgets the bottling layout has; if it has none, add the run
toggle and speed setpoint in a dry run and save the layout (the pack stores layouts server-side, so
they persist).

## Clip 4: Feed the SCADA you already have (OPC UA, both ways)

**Message:** Protocol Bench is the glue in front of your existing systems. A DNP3 RTU and a Modbus
analyzer show up in any OPC UA client, and a web HMI can start a pump on the RTU.

| Do | On screen (callout) | Voiceover |
|----|---------------------|-----------|
| **Open recent → Water lift station.** Pan the diagram: Lift station RTU (DNP3), chlorine analyzer (Modbus) → OPC UA server hub `opc.tcp://:4855` → web HMI | "DNP3 + Modbus in · OPC UA server out" | "A wastewater lift station: the RTU speaks DNP3, the chlorine analyzer speaks Modbus." |
| Start the hub. Points: wet well level, discharge pressure, pump states, chlorine | "Live" | "Protocol Bench turns both into one OPC UA server..." |
| OPC UA panel → add a client connection to `opc.tcp://localhost:4855` → **browse**. Expand the tree to the lift station's nodes, select wet well level, value moving | "Any OPC UA client sees it" | "...so the SCADA you already have just browses to it. Here, Protocol Bench's own OPC UA browser." |
| Browser: the web HMI (`wat-main`). Press **Start pump 2** (hold-to-press or confirm) | "Two-way: web HMI → DNP3 command" | "And it works both ways." |
| Back in the app: Traffic panel shows the DNP3 control (CROB) going to the RTU; pump 2 state flips to running; wet well level starts dropping | "Command sent as a DNP3 CROB · confirmed by the RTU" | "That button just sent a DNP3 control to the RTU, and the RTU confirmed it." |

End beat: wet well level trending down on the chart. Hold 2 s.

## Clip 5 (closer): let an AI agent set it up

**Message:** the service has an MCP server, so an agent can add connections, bind points and check
values while you watch the UI update by itself.

I drive this one over the service's MCP server while OpenScreen records the Protocol Bench window.
The prompt shows on screen (as a caption, or in a terminal beside the app), for example:

> "Add a Modbus connection to the energy meter on 127.0.0.1:5033, bind voltage, current and power,
> publish them to MQTT under plant/energy, then tell me the current power reading."

| Do | On screen (callout) | Voiceover |
|----|---------------------|-----------|
| Prompt appears | "Ask in plain words" | "Or just ask." |
| The UI picks up the edits as they land: a new connection in the Modbus panel, new points, the MQTT output on the diagram | "The app updates as the agent works" | "An AI agent sets it up through Protocol Bench's built-in MCP server, and you watch it happen." |
| The agent's answer: the power reading, matching the Points panel | "Checked against the live point" | — |

End card: **Protocol Bench · Your protocol hub for every stream · Agile Automation**, plus
**agileautomation.ca/products/protocol-bench** (the product page on the Agile Automation site).
Optional second line: "Linux and Windows". No price or tier wording (decided 2026-12-13). The end card
is not in the exported clips yet; it goes on the end of clip 5 and the overview with the voiceover cut.

Note: the UI follows project edits made over MCP (status carries a project revision), so the app
redraws on its own. Dry-run this once to see how long each step takes; speed up the waits in edit.

---

## Editing plan (OpenScreen, done by Claude)

- Cut dead air, misclicks and waits (starts, connects); speed up what's left of them 2–4×.
- Auto-zoom on clicks, plus manual zooms on the Points table, the WITS / LAS panels, the Traffic row
  detail and the dashboard pending → confirmed tile.
- Callouts from the "On screen" column, one style preset shared with the Modbus Bench videos.
- Cut each clip to Mike's voiceover take.
- Export: each clip as MP4 16:9 and one combined overview (4–5 min), with OpenScreen's cursor overlay
  off (the recorded cursor is enough).

## Decisions and open questions

Decided (2026-12-10):

- Clip 4 uses Protocol Bench's own OPC UA browser, not UaExpert: the whole story stays in one product.
- Mike records the voiceover; the clips are cut to it.
- End card links the Protocol Bench product page: https://www.agileautomation.ca/products/protocol-bench
- No price or free-tier wording anywhere in the demos (2026-12-13): stay on what is offered and included.
- No 9:16 shorts (2026-12-13).

Still open (Mike to review):

1. Clip 1's build-from-scratch part: record it live, or skip straight to the finished template? Live
   is more convincing but takes more takes.
2. ~~Clip 2's CAN beat~~: recorded with `vcan0` (2026-12-13).
3. ~~Price or "free tier" wording on the end card~~: none (2026-12-13).

Still to do:

- Mike: record the voiceover, one take per clip.
- Claude: cut each clip to its take, add the end card to clip 5 and the overview, re-export.
- Clip 3's write-back beat waits for dashboard control widgets (phase 5 of `docs/dashboard-plan.md`).
- Optional: replace clip 5's scripted agent session with a recorded real one.
