# Live Go on reMarkable 2 · Mac MVP

## Assignment for the coding agent

Start in the supplied empty repository on Rodrigo’s Mac. Implement the app, run it, test it, and leave reproducible commands. This document is the complete brief. No tablet, existing code, OGS credentials, or prior chat is assumed. Use **Goban** as a working title. Work through the milestones below without waiting for routine design decisions. Keep changes local.

**Success is a human playing a complete live 19×19 game on Online-Go.com (OGS) from the Mac, using the same board UI intended for the tablet.** The player signs in, finds a match, plays with both clocks visible, handles scoring, sees the server result and returns to matchmaking. Include rated play with explicit user selection. Only the human chooses real moves. Never queue, send a move, resign or accept a score on a real account during automated tests.

The eventual device is a reMarkable 2 running **3.28.0.172**, portrait **1404 × 1872**, monochrome, finger and Marker input. The user wants a standalone app launched through AppLoad on XOVI. No terminal or Mac should be needed during eventual play. This milestone ends before device installation. Do not change firmware or install tablet mods.

**Scope** — Live human play only. Start with one supported live 19×19 automatch preset with Japanese byo-yomi. Read the actual negotiated settings. Support resuming an active game. Exclude chat, correspondence, AI, hints, evaluation, review, puzzles, friends, tournaments and general-purpose SGF editing. A deterministic local opponent exists only for development.

## 1 · Prove the execution path first

1. Inspect the repo and local instructions. Detect Mac architecture, macOS, Xcode command-line tools, Rust, Qt 6 and build tools. Use existing tooling where possible. Record tested versions and commit Cargo.lock. Do not assume Apple Silicon, a Homebrew prefix or a particular Qt installation.
2. Pin [AppLoad](https://github.com/asivery/rm-appload) to a tested commit in a reproducible bootstrap script. Keep generated builds and third-party checkouts outside tracked source. Inspect its README, examples, backend-clients, src/AppLoad.h and src/library.cpp. Follow the pinned implementation for resource prefixes, framing, startup and shutdown.
3. Build the upstream desktop emulator early. Upstream suggests running `qmake6 .` then `make` in the checkout and staging apps under `applications_root/`. Locate Qt tools with qmake or qtpaths. Run the upstream backend example and demonstrate a two-way message before building extensive UI.
4. **macOS support is unverified.** If upstream relies on Linux APIs, keep the Mac workflow moving with a small Qt 6 host loading the same QML components and a thin local IPC adapter. Test the real emulator inside a local Linux VM on the Mac if needed. Preserve the build error and document any compatibility patch. A Mac-only host proves the game UI, not AppLoad integration. Report those results separately.
5. As soon as the example works, replace it with a board and two clocks driven by a fake time source. Verify clicks at all corners, a capture, an overtime transition and a clean exit. Continue into real OGS integration in the same assignment.

## 2 · Keep the production code shared

Use **Rust** for state, clocks, networking and AppLoad IPC. Use **Qt 6 QML** for the board and controls. Favor a single-threaded Tokio runtime, serde, a TLS-enabled HTTP client and tokio-tungstenite with rustls. Choose compatible versions and verify TLS roots on the target. Avoid heavy web views, embedded browsers and polling. No direct framebuffer work in v1.

| Suggested location | Responsibility |
|---|---|
| `crates/core` | Pure game reducer, board reconstruction, captures, legality feedback, clock math, injectable time |
| `crates/ogs` | HTTP, OAuth, WebSocket, typed wire messages, reconnect and reconciliation |
| `crates/app` | Rust entry executable, AppLoad bridge, dev fixtures and event scheduling |
| `ui/` | AppLoad root, reusable QML screens, Board, Stone, PlayerClock, manifest, icon, Qt resources |
| `tests/fixtures/` | Scrubbed protocol examples, replay scripts and expected states |
| `scripts/` | Bootstrap, dev host, emulator staging, packaging and profiling |

Use one owner for game state. UI intents flow to Rust. Rust emits a board snapshot on sync, changed intersections on moves, and separate clock/status events. A clock tick must never replace the board model. Record pending move, authoritative move number and connection generation. Discard late events from old connections.

**AppLoad contract.** Use a QML frontend with `loadsBackend: true` and one frontend per game session. Match manifest ID and QML applicationID. The root implements the close signal and unloading function. AppLoad passes a temporary Unix socket path as argv[1] to the backend. Implement the actual upstream framing, including partial reads and bounded message lengths. Use the example client as an interoperability test. The [C++ header](https://github.com/asivery/rm-appload/blob/master/src/AppLoad.h) spells the invokable `sendMessage`, despite the README typo. Handle unload explicitly so timers and sockets stop. Closing the UI must never imply resignation.

## 3 · Build for the actual screen

Use a 1404 × 1872 design surface, scaled uniformly to fit a Mac window, with a 1:1 screenshot mode. Leave the board orientation fixed. Put the opponent above and the local player below. Show both names, stone colors, time remaining, periods remaining and whose turn it is. Keep connection status visible. Use pure black and white, crisp grid lines, nine star points, outlined white stones and a contrasting last-move marker. No animations or blinking separators.

A useful starting geometry is a 1404-pixel square at y=234. Space intersections 72 pixels apart, starting at (54, 288) and ending at (1350, 1584). Use stones about 68–70 pixels wide. Check hit testing after window scaling. No scrolling during play.

- Tap or click to preview, drag to adjust, release to leave a pending stone. Show a large **Play** button to submit and a way to cancel. One deliberate action submits exactly one move. Never submit a drag off the board. Separate Pass and confirm Resign.
- Keep the static grid, stones, preview and clocks independent. Use fixed-width, tabular clock digits. A board Canvas must not read clock properties. Avoid a shared full-screen Canvas. Update the active clock only when the displayed second or period changes.
- Instrument board paints, stone changes, clock text changes and backend wakeups. With a static board and 120 seconds of simulated time, require zero additional board paint requests after settling. Run a real-time idle profile too. Report CPU and wakeups with tools available on the Mac.
- AppLoad’s [QTFB region handling](https://github.com/asivery/rm-appload/blob/master/src/qtfb/fbmanagement.cpp) and [FBController](https://github.com/asivery/rm-appload/blob/master/src/qtfb/FBController.cpp) belong to its external framebuffer path. Native QML follows Qt rendering rules. A stable board paint counter cannot establish the physical E Ink refresh area or battery life. Consider QTFB only after device measurements.

## 4 · Implement OGS against the live specification

Read the [developer hub](https://docs.online-go.com/), [OAuth guide](https://docs.online-go.com/oauth2.html), [wire protocol](https://docs.online-go.com/goban/modules/protocol.html), [client commands](https://docs.online-go.com/goban/interfaces/protocol.ClientToServer.html), [server events](https://docs.online-go.com/goban/interfaces/protocol.ServerToClient.html) and [official Goban source](https://github.com/online-go/goban). Record the versions or access date. Verify URLs, message envelopes, enum values, coordinate encoding and time units against the current sources. Use raw WebSockets with OGS framing. Old Socket.IO examples are obsolete.

1. **Sign-in.** Use system-browser OAuth authorization code with PKCE S256, random state and an exactly registered redirect URI. For Mac development use a loopback callback if accepted. Use a public client. Keep credentials out of QML, logs, fixtures and Git. Store refresh tokens in macOS Keychain or use memory-only sessions initially. Supply a placeholder config and clear registration instructions. Isolate browser and credential storage behind adapters for later tablet sign-in. Never embed a confidential client secret.
2. **Authenticate the socket.** Use the authenticated HTTP session to fetch `/api/v1/ui/config`. Obtain `user_jwt` for `authenticate`. Confirm the returned user matches the expected player. Handle expiry and reauthentication. Verify this path early with read-only requests when credentials are available.
3. **Find or resume.** Support `automatch/find_match`, cancellation, matching events and resuming an existing live game. Verify supported presets and rating behavior before showing them. Display the actual terms before queueing. If automatch cannot provide an unranked test game, support joining an agreed private challenge by game ID. Never silently fall back to rated play.
4. **Synchronize.** Send `game/connect` with game ID and `chat: false`. Consume `game/:id/gamedata`, move, clock, phase and result events. Rebuild from initial stones, handicap, rules and move history. Map coordinates and pass using protocol fixtures. Validate occupied points, captures, suicide and ko against the negotiated rules. Treat the server as authoritative. Handle unsupported rules explicitly.
5. **Submit.** Use `game/move` and the documented pass encoding. Initially omit the optional client clock so the server calculates it. Lock submission while pending. Handle error replies and broadcasts in either order. Use `game/resign` only after confirmation.
6. **Recover.** On stale connection, show “Reconnecting”, mark clocks uncertain and disable submission. Reconnect with bounded backoff and jitter, authenticate, resubscribe and reconcile with authoritative state. If disconnected after sending, check history before clearing pending state. Never automatically replay an ambiguous move. Recover after Mac sleep. Do not imply that disconnecting pauses the game.
7. **Finish.** Handle two passes, dead-group selection, opponent changes, disagreement/resumption, acceptance and final outcome. Verify `game/removed_stones/set`, `accept` and `reject` payloads against the docs. Invalidate acceptance when proposals change. Display authoritative score, resignation or timeout and return to matchmaking. A second pass alone does not end the UI session.

### Clock correctness and power

Use `net/ping` and `net/pong` to estimate latency and server offset. Report `game/latency` as recommended for live play. Anchor server clock snapshots to monotonic time. Recompute remaining time from elapsed duration on each wake. Never decrement an integer counter blindly. Respect start mode, pauses, turn changes, main time, period resets and consumed periods. Show both clocks as MM:SS with hours when needed and explicit remaining byo-yomi periods. Keep the inactive clock still. Follow the reference client for rounding and boundaries. Only a server result ends a timed game.

Schedule the next visible second boundary. Wake otherwise for input, socket traffic, necessary keepalives and recovery. Avoid per-second HTTP calls, animation loops and frequent wakeups while paused. Prevent Mac idle sleep only during a live game if needed, then release the assertion. No battery-runtime claims from Mac measurements.

## 5 · Deliver and verify

Expose the following commands at the repo root. These are interfaces to implement in the empty repo.

| Command | Expected result |
|---|---|
| `make doctor` | Check tools, architecture and required config without printing secrets |
| `make dev` | Launch a deterministic playable local fixture on the Mac, no credentials or OGS traffic |
| `make emulator` | Stage the native desktop package and launch upstream AppLoad |
| `make live` | Open the real sign-in and lobby, idle until the human acts |
| `make test` | Run Rust and QML tests plus a fake OGS server replay without production writes |
| `make profile` | Show clock, board paint, idle CPU and wakeup measurements |
| `make package-rm2` | Produce a clean tablet app directory and archive, with architecture checks |

Package `dist/rm2/goban/` with `manifest.json`, `icon.png`, `resources.rcc` and executable `backend/entry`. Compile QML resources with compatible Qt rcc. Verify the resource entry path. Use a Mac or Linux host binary for the corresponding emulator. For the tablet, target 32-bit ARMv7 Linux hard-float, evaluating `armv7-unknown-linux-musleabihf` for a static build. Verify the ELF architecture, interpreter, dependencies and executable mode before declaring packaging successful. Runtime compatibility remains a device test. The eventual install directory is `/home/root/xovi/exthome/appload/goban/`.

### Acceptance checklist

- [ ] Fresh checkout instructions work. Local mode requires no account. README includes controls, exact launch commands, dependency versions and known limitations.
- [ ] Tests cover corner coordinates, scaled taps, capture, ko, pass, double-submit prevention, rejected moves, duplicate/out-of-order events, lost acknowledgement and reconnect.
- [ ] Fake-time tests cross main time into byo-yomi, reset on a legal move, consume a period, pause, resume, correct drift and recover after a long sleep. A fake-server replay completes scoring and returns to the lobby.
- [ ] Save 1:1 screenshots for midgame, byo-yomi, reconnect and scoring. Include the 120-second paint-counter result. Confirm the app exits without leaving a backend running.
- [ ] Demonstrate the same QML and Rust IPC in upstream AppLoad. Record host OS, pinned commit and any patches. Verify the ARM archive separately.
- [ ] Human acceptance run covers sign-in, match, live moves, both clocks, scoring or other result, and return to lobby. Verify rated capability separately if the human chooses it. Never claim a simulated game as a live pass.

If OGS registration or a human opponent is unavailable, finish all independent implementation and tests. Give Rodrigo the exact missing registration field or manual action and a short live-test script. Report each check as passed, failed or unverified with evidence. Keep Mac host, upstream emulator, live OGS and ARM packaging results separate.

**Next milestone on hardware** — Validate AppLoad launch and exit on firmware 3.28.0.172, tablet authentication, finger and Marker precision, physical clock refresh, ghosting, Wi-Fi continuity, sleep inhibition and unplugged battery drain. Compare static board, connected idle, connected clock and simulated play under the same conditions. No hardware work is required to start this repo.
