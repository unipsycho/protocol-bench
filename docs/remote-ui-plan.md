# Protocol Bench: remote UI over the network (on hold)

Status: on hold, 2026-12-15. Do not build until Mike has talked to the customer who asked about it
and confirmed it fits their IT setup. Until then Protocol Bench stays local only: the UI and service
on the same machine, with the web dashboards as the way to show live data to many people.

## The question

A possible customer asked whether the UI could run on one PC and connect to the service on another.

## How it works today

- The service listens for the UI on `127.0.0.1` only (`pb-service/src/server.rs`), so other PCs can't connect.
- The UI finds the service through `ipc.json` (host and port) and `ipc.token` in the config folder.
  The service writes both files on its own machine.
- The UI client (`pb-ipc/src/client.rs`) connects to whatever host is in `ipc.json`.
  `resolve_loopback` does not actually require a local address.
- The token is created once and kept. It is a hex timestamp (`pb-<nanos>`), so it's easy to guess.
  That's fine for local use but not on a network.
- The connection is plain JSON over TCP, with no encryption.
- Connection timeouts are 250 ms to connect and 800 ms for reads and writes. These are tuned for localhost.
- The web dashboards (`pb-dashboard`) already listen on `0.0.0.0` (port 8780 by default) and can be
  viewed from any browser on the network. They are display only.

## Options considered

- **SSH tunnel:** works with no code changes (fixed `PB_IPC_PORT`, forward the port, copy
  `ipc.json` and `ipc.token`). Rejected as the answer for customers because IT often blocks SSH, and
  copying files by hand is clumsy.
- **Open the plain port to the network:** rejected. It isn't encrypted and the token is weak.
- **TLS on the service's own port:** the chosen direction, described below.

## Plan (TLS remote UI)

TLS works the same on Windows and Linux. The project already uses **rustls**, which is pure Rust:
the MQTT client and WebSocket pack use it. No OpenSSL and no Windows-specific TLS code are needed.

1. **Service setting for where to listen.** The default stays local-only and plain, as it is today.
   An "Allow remote UI" option adds a TLS listener on a fixed, configurable port and address.
2. **Self-signed certificate.** The service creates its own certificate on first start with `rcgen`
   (pure Rust) and keeps it in the config folder. Follow the `pki/` layout used for OPC UA
   (`own / trusted / rejected`).
3. **Pairing.** The service shows a short pairing code and its certificate fingerprint. In the UI,
   "Connect to…" asks for `host:port` and the code. The UI then pins the certificate, the way SSH
   remembers a host the first time, and reconnects later with no prompts. No files are copied by hand.
4. **Strong token.** Remote clients get a random 256-bit token from a proper random source, issued at pairing.
5. **UI "Connect to…" dialog** with a list of recent service hosts. Local connection stays the default.
6. **Remote timeouts.** Remote connections get longer connect and read timeouts than localhost.

### Windows and IT

- Windows Defender Firewall needs an inbound rule for the port. The installer can add it.
  On Linux it depends on the distro's firewall (ufw or firewalld).
- A single fixed TCP port is easier for IT to approve than SSH. Some sites still block anything they don't recognize.
- Optional, only if a customer needs it: carry the same connection over WebSocket on TLS (WSS),
  possibly on 443, so it can pass through web proxies.
- If the service must stay up with nobody logged in, it needs to run as a Windows service or a
  systemd service. That's separate work, but it usually comes up with remote use.

### Still open

- **File dialogs when the UI is remote.** Opening a project, LAS files, followed files and similar
  choices give paths that the service opens on its own machine. Decide whether the UI browses the
  service PC's disk through the service, or whether remote mode only allows typing paths.
- Whether more than one UI may be connected at once, and how edits from both are handled.
- Whether remote access needs per-user accounts or read-only access, or whether one paired token per UI PC is enough.

## Questions for the customer

- What do they need to do from the other PC: edit and configure, or only watch? If only watch, the
  dashboards may already be enough.
- Does the UI PC reach the service PC over the same network, a VPN, or across a firewall or other network boundary?
- Will their IT allow one inbound TCP port to the service PC? Do they require a proxy, or allow only 443?
- Do they need the service running as a Windows service, with nobody logged in?
- How many people would connect at once?
