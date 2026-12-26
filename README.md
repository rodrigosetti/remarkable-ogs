# Goban for reMarkable 2

Play Go on the reMarkable 2. Goban runs in [AppLoad](https://github.com/asivery/rm-appload) and fits the board, both clocks and move controls on one portrait E Ink screen. Tap to preview a stone, then tap **Play** to commit the move.

<img src="docs/practice.png" width="320" alt="Preview of the reMarkable board after 40 moves, with Black to play and both clocks visible">

| Play mode | What you need |
| --- | --- |
| [Offline against GNU Go](#play-offline-against-gnu-go) | Just the tablet. The engine runs on the device. |
| [Remote engine](#play-against-a-remote-engine) | A trusted Go Text Protocol (GTP) server over TCP. |
| [Online Go Server (OGS)](#play-on-ogs) | An OGS-enabled package, an OGS account and a phone for pairing. Human play only. |

**Tablet status:** An earlier build launched offline and played GNU Go’s opening move on reMarkable 2 firmware 3.29.1.0 with AppLoad 0.6.0. Host and ARM package checks do not verify a new package on the tablet or qualify other firmware or devices. Wi-Fi continuity, phone pairing and live OGS play still need device testing.

[Install a package](#install-on-remarkable-2) · [Build from source](#build-for-remarkable-2) · [Board controls](#board-controls) · [Tests](#reproduce-the-checks) · [License](#license)

**Settings** opens from the main lobby without signing in. **Tap to play** is off by default. Changes save immediately and apply to this device, not an OGS account.

## Review saved games

On a confirmed result from GNU Go, a remote engine or OGS (live or correspondence), tap **Save game** to keep the played game. Saving leaves you on the result screen. Once saved, the same button becomes **Review game** and opens that saved record directly. If saving fails, the result stays open and you can try again. Leaving with **Lobby** or **Back to games** does not save automatically.

Choose **Game Library** in the main lobby to browse saved games. No sign-in, network or engine is needed. Records are SGF files stored only on this device (`/home/root/.goban/library/` on reMarkable); they are not uploaded or synced to OGS. The list shows games newest played date first. Each row shows Black and White, known ranks, date, source, board size and result (`B+R` means Black won by resignation, `W+T` means White won on time). Use **Previous** and **Next** to change pages.

Tap a row to open the final position of the played game. **First** shows the setup before move 1. Step with **Previous** and **Next**, jump with **−10** and **+10**, or go to **Last** on the selected line.

Tap a stone to jump to the move that placed it. The board, last-move dot and move counter show the position just after that move. **Next** still follows your selected line, even if the jump took you back before a fork. Tapping the stone placed by the current move or a stone still on the board from setup does nothing. Stone jumps are off while trying unsaved moves or editing annotations.

At a fork, tap a letter on the board to follow that move. **A** is the actual game when play continued there. Other letters follow save order. A saved pass appears below the board, for example **B: Pass**. The **Next** button shows which move it will follow, initially **Next: A**. Saved variations use the same navigation controls as the actual game. **Previous** retraces your selected line without switching it. At the recorded end, **Next** stops; tap a letter to explore beyond the result. **Return to main line** restores the actual game at the fork.

Lines that start with the same moves or passes share one path until they diverge. Their original comments and markings stay separate in the saved game.

Tap an unmarked empty intersection or **Pass** to start an unsaved variation, even at the end or inside another variation. Drag to adjust before releasing, or lift off the grid to cancel. Colors alternate automatically. **Step back** undoes one trial move; undo the first to return to browsing. These gestures work the same with **Tap to play** on or off and never send moves to OGS or an engine.

**Save variation** keeps the line in the local game without changing the played moves or result. Matching moves follow existing branches rather than making duplicates. If saving fails, the trial stays open for retry. If another review changed the game, note your moves and reopen the game to try them against the latest version. **Discard** returns to where you started. **Back to library** asks before dropping unsaved moves. Save before closing the app.

<img src="docs/review-fork.png" width="280" alt="A marks the actual move and B and C mark saved variations"> <img src="docs/review-saved.png" width="280" alt="After tapping a white stone, review shows Move 2 of 10 and still follows variation B"> <img src="docs/review-trial.png" width="280" alt="An unsaved capture and pass with step back, discard and save controls">

To annotate the position at the current move, tap **Annotate**. Choose **Triangle**, **Circle**, **Square** or **Cross**, then tap a stone or an empty intersection. Tap the same shape again to remove it, choose another shape to replace it, or use **Erase**. These taps never play a stone or switch variations. **Edit comment** opens a text field; use **Clear comment** to remove its contents and **Done** to return to the board. **Save** writes the marks and comment to that SGF node; **Cancel** discards both. If saving fails, the draft stays open so you can retry or cancel. Comments appear below the board; **Read comment** opens the full text. Other moves and sibling variations keep their own annotations.

**Back to library** returns to the same page. If a game can’t open, choose another row or retry. **Back to main lobby** leaves the library.

To remove saved games, tap **Select**, then tap rows to check or uncheck them. Selections carry across pages. Tap **Delete**, check the game name or selected count, then tap **Confirm delete**. **Keep games** returns to your selection without deleting anything; **Cancel** leaves selection mode. Deletion removes only the confirmed local SGFs, including any review edits stored in them. It does not change games on OGS, your account, or your settings.

<img src="docs/library.png" width="320" alt="Game Library with eight saved games and page controls"> <img src="docs/review.png" width="320" alt="Review of a saved game with move navigation below the board"> <img src="docs/library-delete.png" width="320" alt="Confirmation before deleting four local games selected across two pages">

## Play offline against GNU Go

On the tablet, open **AppLoad → Goban → Offline game**. No computer, account or network connection is needed. Offline games cannot affect your OGS rating.

Choose **9×9**, **13×13** or **19×19** (the default), choose Black or White, set the level with **− / +** (0–10, initially 3) and tap **Start game**. Goban remembers the board size and level of the last offline game you successfully started, not the game position. Higher levels may take longer; they are not kyu ranks. GNU Go thinks only on request. Games are untimed, with Chinese area scoring and 7.5 komi. Black plays first. **Undo** takes back your move and GNU Go's reply, not an opening move by GNU Go.

Two consecutive passes bring up GNU Go's proposed dead stones. Tap groups to correct them. Tap an empty territory square to exclude that point from the count; tap the same intersection to restore it. **Accept score** counts living stones and surrounded points after removal. **Reject & resume** continues play. **Lobby** after a result returns to the launch screen. Closing the app ends offline play.

## Play against a remote engine

Choose **Remote engine** instead of signing in. Enter the server’s private IPv4 address and TCP port. Tap **Done** beside the port or tap outside the fields to close the keyboard. Goban also accepts loopback for testing. Use a trusted connection only: there’s **no authentication or encryption**. You don’t need an OGS account.

Choose an opponent without restarting the server:

- **KataGo** uses normal engine search.
- **Modern human** or **Classical human** imitates a player from 20k to 9d. Classical uses openings from before AlphaZero influenced human play.
- **Historical pro** imitates professional play around a year from 1800 to 2023. Use **−10 / +10** for decades and **− / +** for individual years. These profiles imitate style, not a guaranteed playing strength.

Choose **9×9**, **13×13** or **19×19** (the default), **Black**, **White** or **Random** (drawn once per game), **Low**, **Normal** or **High** move variety, and whether the bot can resign. Higher variety gives less likely moves more chances. You can always resign yourself. Tap **Start game**. Goban remembers the last successful connection and choices, including board size, not the board. If the engine refuses a size, choose another size or server; Goban does not switch sizes for you.

Games are untimed, with AGA area scoring, situational superko and 7.5 komi. KataGo searches for up to five seconds per move and keeps thinking on your turn. Play, undo and scoring work as in an offline game.

Goban speaks Go Text Protocol (GTP) over TCP. Other servers need `undo` and `final_status_list dead` in addition to standard setup and play. For a plain GTP engine without KataGo extensions, configure AGA rules on the server and leave the opponent on **KataGo**, variety on **Normal** and bot resignation on **Yes**. Human styles require the additional HumanSL model. [Its training data is mostly 19×19](https://github.com/lightvector/KataGo/issues/1020), with fewer smaller-board games, especially from strong players.

If a reply is lost, Goban reconnects once and replays the moves from memory. If that fails, restore the connection or restart the server at the same address and tap **Reconnect**. **Leave game** discards the board after confirmation. Closing the app also ends the game.

### Serve KataGo from a Mac

Use a trusted private network shared by the Mac and device. Install Homebrew KataGo (`brew install katago`) and use Python 3.9 or newer. From the checkout root, run `make katago`.

The launcher loads both the Homebrew model and [HumanSL](https://github.com/lightvector/KataGo/releases/tag/v1.15.0). The first launch downloads HumanSL (~97 MiB), verifies its SHA-256 and caches it under `.work/katago/` alongside the KataGo logs.

Wait for **KataGo ready**. Allow incoming connections if macOS asks and leave the terminal open. Enter the printed address and port on the **Remote engine** screen. Each connection gets a fresh engine. Press Ctrl-C on the Mac to stop serving.

The default is the Mac's default-route private IPv4 address and port `19190`. To select another interface or port, use e.g. `make katago KATAGO_HOST=192.168.1.42 KATAGO_PORT=19191`. Use the Mac's address, not the tablet's. **No authentication or encryption**: don't forward the port or use public Wi-Fi. The server accepts one client at a time and only forwards gameplay and configuration commands, not file access or streaming analysis.

If the tablet times out, look for `Connected:` in the terminal. If it never appears, check macOS **Privacy & Security → Local Network** for your terminal, incoming firewall permissions for Python, and that the Wi-Fi network allows devices to reach each other.

## Board controls

Choose **9×9**, **13×13** or **19×19** before starting an offline or remote game or searching for a rated Quick Match. Each mode remembers its own selection; previous installs without a saved size start at 19×19. A smaller grid still fills the board's width, with more space between intersections.

Turn on **Settings → Board → Show coordinates** to see letters across the top (skipping I) and numbers down the left (from the board size to 1). This device-wide setting is off by default and saves immediately. It applies during play, scoring, results and [saved-game review](docs/board-coordinates.png), but not to lobby thumbnails.

In an online game **your clock is always below**; the board does not rotate. By default, on your turn, press an empty intersection, drag to adjust and release to preview. **Play** submits. To clear the preview without playing, tap its intersection again, tap **Cancel**, or drag off the grid.

With **Settings → Tap to play** on, lifting your finger on a legal intersection plays the stone in new and resumed OGS live games, offline GNU Go games and remote engine games. Drag to adjust before lifting, or lift off the grid to cancel. **Play** and the preview **Cancel** button are hidden. Pass and resignation still require confirmation. Correspondence always requires **Play**.

For an online undo, clear any preview and choose **Request undo**. If your opponent has replied, the request can cover both moves. Check the move count in the prompt. You can **Withdraw request**; your opponent can **Accept undo** or **Decline undo**. A request does not pause the clock. Only an accepted undo changes the board, which reloads from OGS.

Tap **Pass → Confirm pass** to skip your turn or **Resign → Confirm resignation** to concede. Tap **Keep playing** to cancel either action.

After two passes, solid squares show Black territory and outlined squares show White territory. Crosses mark dead stones only. Tap stones to change the proposal and update the count. Chinese and AGA count stones plus territory; Japanese counts territory plus prisoners. Totals include komi and any handicap compensation. The online count is an estimate until OGS supplies the score. OGS decides the winner, margin and final territory. A dash means a score component is unavailable.

Changes invalidate agreement. **Reject & resume** disputes the proposal. **Accept score** accepts the displayed proposal; wait for OGS to confirm the result. **Lobby** leaves a finished board; in correspondence you can also use **Back to games** to return to the list.

## Play on OGS

1. [Install an OGS-enabled prerelease when available](#install-on-remarkable-2), or [build Goban with your own public OGS client ID](#build-for-remarkable-2).
2. [Pair with your phone](#sign-in-on-remarkable-without-a-computer).
3. Check the account name in the lobby. Goban shows known OGS ranks after account and player names, for example `Alice [17k]`. Engine levels and style settings are not player ranks. Nothing is queued on launch or login. Tap **Back to main lobby** to disconnect from OGS and choose **Offline game** or **Remote engine**. This keeps the saved account on the tablet.

Both flows support human one-on-one games on square **9×9**, **13×13** and **19×19** boards with Japanese, Chinese or AGA rules. Opening an existing game uses its actual size without changing your Quick Match preference. For free handicap placement, Black places the indicated stones before White plays. Continue unsupported games on OGS.

### Play live

Tap **Resume live game** in the OGS lobby, then **Resume** on an ongoing live Fischer or byo-yomi game. This is also how you recover an active game after closing Goban. To play an unrated live game or use custom timing, arrange a challenge with another human on OGS, then resume it in Goban.

When there are no supported live games to resume, tap **Play live** to open **Rated Quick Match**. **Only if you want a rated game**, select a board size and tap **Find rated game** to start searching immediately. Changing the size does not start a search. Tap **Cancel search** while waiting; closing Goban does not guarantee cancellation. The human Quick Match API has no unranked option. One [flexible search](https://github.com/online-go/online-go.com/blob/main/src/views/Play/QuickMatch.tsx) requests that size only, no handicap, ±3 ranks and preferably AGA (Japanese also accepted). Check the actual clock, rules, komi and **Rated** label in the game.

| Quick Match size | Preferred live Fischer | Also accepts live byo-yomi |
| --- | --- | --- |
| 9×9 | 3 min + 10 s per move, 30 min cap | 5 min + 5 × 30 s |
| 13×13 | 5 min + 10 s per move, 30 min cap | 10 min + 5 × 30 s |
| 19×19 | 10 min + 10 s per move, 60 min cap | 20 min + 5 × 30 s |

For **40 minutes + 10 seconds per move**, arrange a custom live Fischer game on a supported board size on OGS and use **Resume**. Quick Match only offers [preset clocks](https://github.com/online-go/online-go.com/blob/main/src/views/Play/SPEED_OPTIONS.ts), not custom starting times.

For Fischer games, the line above the board shows the starting time, per-move increment and bank cap. Each player’s clock shows only the time remaining.

Goban dismisses OGS start and end notifications for the live game you open, including on the result screen. It leaves other games and your email preferences alone. OGS decides whether to send email.

### Correspondence

Current correspondence games appear directly in the OGS lobby, along with how many need attention and the total. **Your turn** and **Needs scoring** come before **Waiting**, with the nearest known deadline first within each group. Rows show your color, board size, move number, rating and remaining time when known. A board thumbnail shows the confirmed position and dots the last stone, unless the last move was a pass. If the current position is unknown, the row stays visible without a thumbnail. If you have more than seven games, use **Previous** and **Next** to change pages. OGS updates the list as games change; tap **Refresh** to check now, or **Retry** if the list is stale or could not load. A row marked **Use OGS** can’t be opened here; the row explains why, for example a bot or team game, unsupported terms or missing details.

Tap the game row on either player’s turn. When it’s your turn, preview a stone and tap **Play** to submit it. **Back to games** clears a preview and returns to the same page of the OGS lobby (or the last available page if the list shrank) without submitting a move, resigning or pausing. Tap a row marked **Needs scoring** to review dead groups and [accept or dispute the score](#board-controls).

**Settings → Correspondence → Auto-advance** is off by default and saves immediately for this device. After OGS confirms a stone submitted with **Play**, Goban opens the first other supported game marked **Your turn** or **Needs scoring**, in list order across all pages. If none qualifies, it returns to the OGS lobby. Previewing, going back, passing and scoring do not auto-advance. Goban stays on the board while it checks an uncertain move and if OGS rejects or cannot confirm it.

Correspondence supports Fischer, byo-yomi, Canadian, absolute, simple per-move clocks and untimed games. Long clocks show days and hours, then hours and minutes, then minutes and seconds under an hour. Goban shows current pauses reported by OGS. A weekend, vacation or player pause freezes the correspondence clock but can still allow a move on your turn. Moderator, system and unknown active pauses block play; the board shows the lock reason below the turn. During stone removal the clock is frozen and the board is in scoring mode. Manage pauses and vacation on OGS, not in Goban.

This is for **existing games only**. Create and accept correspondence challenges on OGS. Goban doesn’t offer correspondence matchmaking, chat, analysis, conditional moves, notifications or vacation management.

### If a move is uncertain

Wait for Goban to reconnect and show the position confirmed by OGS. If it cannot confirm the position, tap **Reconnect** when offered or check the game on OGS. Check the stone and whose turn it is before trying another action. Goban locks play while it checks and never resends an unconfirmed move. A question mark means clock time is uncertain. **Leaving a game, disconnecting or closing Goban does not resign or stop a running clock.** OGS owns the position, timeouts and final result.

Japanese games use simple ko, Chinese games use positional superko and AGA games use situational superko (same stones and same player to move). None allows self-capture.

## Sign in on reMarkable without a computer

**Download users:** The OGS-enabled prerelease embeds Goban's public OAuth client ID. No app registration, `.env` or client secret is needed; pair with your own OGS account below.

**Source builders using their own client ID:** In [OGS applications](https://online-go.com/oauth2/applications/), include `https://rodrigosetti.github.io/remarkable-ogs/` in your public app's **Redirect URIs**, with the trailing slash. Keep the Mac redirect if you use it. If scanning goes straight to OGS instead of the pairing page, check that the tablet isn't still running an older build.

1. Connect both devices to the same trusted private IPv4 Wi-Fi. Guest networks that isolate clients won't work. Tap **Pair with phone** and scan the QR with your camera within five minutes. Don't share it.
2. On `rodrigosetti.github.io/remarkable-ogs/`, check that the address matches the tablet and tap **Continue to OGS**. Sign in only on `online-go.com` and approve Goban. Stay in the same browser tab. Check the address again, tap **Return to Goban** and allow local network access if prompted. Wait for the account name on the tablet. If pairing expires or the browser loses the session, cancel on the tablet and scan a fresh QR.
3. On later launches tap **Sign in as** followed by your OGS username. If you paired with an older version, tap **Sign in with saved account** once to update the name. No phone is needed until authorization expires or is revoked. **Forget saved account** removes the saved username and refresh token; revoke access on OGS too if the device is lost. Both files are outside the app in `/home/root/.goban/`, owner-only (0600) and **not encrypted**. Root can read them. No password or access token is saved.

The local address is **not** an OGS redirect. Changing networks needs no registration edit. The [static pairing page](docs/index.html) remembers the address and random state in that browser tab. GitHub Pages receives the one-time code and state in the OGS callback URL, as does the tablet over local HTTP. The tablet alone holds the PKCE verifier and exchanges the code with OGS over HTTPS. Neither the page nor GitHub receives your OGS password or tokens. Use only a pairing page you trust.

## Install on reMarkable 2

Look on [GitHub Releases](https://github.com/rodrigosetti/remarkable-ogs/releases) for an entry marked **Pre-release**; it may not be the **Latest** release. When one is published, download `goban.tar.gz` and `SHA256SUMS` from the same entry's **Assets**, not GitHub's automatic **Source code** archives. Drafts are not public. If the two assets are not available, [build from source](#build-for-remarkable-2) instead.

On your computer, put both files in a fresh directory and run the following from that directory. This also works with the two files from a local source build. Proceed to the tablet only if the command succeeds and reports `goban.tar.gz: OK`. If the checksum fails, download both files again from the same release; do not extract or copy the failed download.

```sh
shasum -a 256 -c SHA256SUMS &&
tar -xzf goban.tar.gz &&
test -f goban/manifest.json &&
test -f goban/resources.rcc &&
test -x goban/backend/entry &&
test -x goban/backend/gnugo &&
test -f goban/gnugo-3.8/gnugo-3.8.tar.gz
```

1. Use a reMarkable 2 **already configured with XOVI and AppLoad**. Quit Goban if it is running. Using your existing SSH access, check `/home/root/xovi/exthome/appload/`. If it already contains `goban/`, move that entire directory to a unique backup location outside the `appload/` directory before copying anything in. Do not merge files from two versions.
2. Copy the extracted `goban/` directory into `/home/root/xovi/exthome/appload/`, preserving executable permissions (for example, with `scp -rp` from your computer). The result must be `/home/root/xovi/exthome/appload/goban/manifest.json`, with both executables in `goban/backend/`, not an extra `goban/goban/` layer.
3. Launch **Goban** from AppLoad. For rollback, quit Goban, move the new `goban/` out of `appload/`, then move the backup back to the original `goban/` path and relaunch. Saved OGS account files are separate under `/home/root/.goban/`; replacing the app does not back them up or clear them.

No XOVI/AppLoad installation or firmware change is part of this procedure. The package includes offline GNU Go. If you want to play on OGS with a downloaded package, [pair with your phone](#sign-in-on-remarkable-without-a-computer).

## Build for reMarkable 2

The target is reMarkable 2. Ubuntu 24.04 (x86-64) and macOS are build hosts, not supported player platforms. A locally built offline package does not need an OGS account or client ID.

On Ubuntu, follow the [headless setup](#headless-checks-on-ubuntu-2404-x86-64) through `make bootstrap`. On macOS, install Xcode with its command-line tools, Git, Make and stable Rust via [rustup](https://rustup.rs/). Use [uv](https://docs.astral.sh/uv/) to download Qt locally, or supply Qt 6 with Qt Quick, Qt Test, `qmake`, `rcc` and `qmltestrunner`.

```sh
git clone https://github.com/rodrigosetti/remarkable-ogs.git
cd remarkable-ogs
make bootstrap     # fetch pinned AppLoad; fetch Qt 6.9.3 into .work if needed
make doctor        # tools, targets and presence of OGS_CLIENT_ID, not its value
```

Set `QMAKE` to a Qt 6 qmake executable to override discovery. Downloads and native builds live under `.work/` and `target/`. The first build needs access to the Cargo registry. No tablet or system Qt modification is needed.


The build needs `rustup`, `uv`, `cc`, GNU Make, `curl`, `shasum`, `sed`, `file`, `tar` and `llvm-readelf` or `readelf` (Homebrew `llvm` is detected). It adds `armv7-unknown-linux-musleabihf`, installs Zig 0.14.1 and cargo-zigbuild 0.25.1 under `.work/arm`, and downloads and verifies GNU Go 3.8.

**Optional, for OGS only:** At [OGS OAuth applications](https://online-go.com/oauth2/applications/) register **Goban** as **Public**, grant **Authorization code**, with `https://rodrigosetti.github.io/remarkable-ogs/` for phone pairing and optionally `http://127.0.0.1:8765/callback` for Mac development. The client requests `read write` with PKCE S256. On a fresh checkout, run `cp .env.example .env` and fill in `OGS_CLIENT_ID=` or export `OGS_CLIENT_ID` in the shell. Use only your own `.env` shell file. Never put a secret, password, token or JWT there.

```sh
make package-rm2
```

Use `make package-rm2-release` for an OGS-enabled release build. It requires a nonblank, exported public `OGS_CLIENT_ID`, does not load `.env`, and does not print the ID. Plain `make package-rm2` still allows a local build without OGS sign-in.

Both targets load the packaged UI on the host and check that both executables are static hard-float ARMv7 ELF binaries. They write `dist/rm2/goban/`, `dist/rm2/goban.tar.gz` and `dist/rm2/SHA256SUMS`. Follow the [installation instructions](#install-on-remarkable-2) using the two local files in place of downloads. **The build does not install anything on the tablet or change its firmware.**

Identify a build from a clean checkout by recording `git rev-parse HEAD`, the archive checksum and whether an OGS client ID was configured, not its value. Configuration is not proof of sign-in.

## Development host

The macOS test harness runs the tablet’s Qt Quick interface and Rust backend without hardware:

- `make dev` opens a deterministic practice fixture with no account or OGS traffic. Click below the white stone on the upper-left star point, then **Play** to capture. The opponent answers a pass with a pass. **Undo** takes back both moves up to the starting position.
- `make live` opens the real launch screen. Install GNU Go 3.8 (`brew install gnugo`) to test offline play. For loopback KataGo testing, run `make katago KATAGO_HOST=127.0.0.1` in a separate terminal.
- For a manual sign-in check, keep port 8765 free, choose **Sign in with OGS** and authorize in the system browser. Sessions are memory-only. The host requests an idle-sleep assertion during live play and scoring only; closing the lid can still interrupt play.
- `GOBAN_PAIRING=1 make live` tests phone pairing and stores the refresh token under `$HOME/.goban/`.

## Reproduce the checks

| Command | What it runs |
| --- | --- |
| `make quality` | Require clean Rust formatting and Clippy, checked release arithmetic, a warning-free host and C++ tests, QML lint, strict Python types, Ruff lint and format, and ShellCheck. Install the tools below first. |
| `make test` | Rust rules, clocks, IPC, OAuth and loopback WebSocket replay; Qt Quick gesture and rating tests; host smoke test and idle sign-in. No production writes. |
| `make test-release-eligibility test-release-draft` | Exercise eligibility, draft creation and interrupted uploads with disposable Git histories and a loopback release API. Requires Git and Python 3.11+; no GitHub credentials or external network access. |
| `make acceptance-board` | Check shared touch, pixel and GNU Go referee drivers on 9×9, 13×13 and 19×19 boards, without launching a game mode. |
| `make acceptance-library` | Browse synthetic SGFs on all three sizes, return to offline GNU Go, check deletion and retry a failed variation save. Reopen and navigate sibling, nested and post-game lines after relaunch. Screenshots: `dist/acceptance-library/`. |
| `make acceptance-tap-to-play` | Check the saved device setting, release-to-play gestures and confirmations with loopback OGS (new and resumed live games), local GNU Go and loopback GTP. Check that turning it off restores **Play** and that correspondence always requires **Play**. |
| `make acceptance-result-save` | Check result controls, local save and direct review at tablet size with GNU Go, loopback GTP and loopback OGS live and correspondence fixtures. Screenshots: `dist/acceptance-result-save/`. |
| `make acceptance-library-lifecycle` | Save short GNU Go, loopback GTP and loopback OGS (live and correspondence) results across all three board sizes. Edit a variation and the played line, reopen both offline from the main-menu library, then cancel and confirm a deletion and verify the surviving games after another launch. Checks rendered state and command isolation with disposable storage; no accounts or tablet. Screenshots: `dist/acceptance-library-lifecycle/`. |
| `make acceptance-offline` | Play GNU Go through the real launch screen on 9×9, 13×13 and 19×19 as both colors. Checks rendered stones, undo, scoring, results and remembered size and level after relaunch. Screenshots: `dist/acceptance-offline/`. |
| `make acceptance-remote` | Play through scoring against KataGo and check openings for every HumanSL style on 9×9, 13×13 and 19×19. Checks board pixels, undo, recovery, scoring, resignation and rejection of an unsupported size. Screenshots: `dist/acceptance-remote/`. |
| `make acceptance-correspondence` | Switch between synthetic 9×9, 13×13 and 19×19 games. Check lobby pagination and list updates, scoring, account changes, move recovery, and Auto-advance settings persistence, ordering and fallback. Screenshots and `result.json`: `dist/acceptance-correspondence/`. No GNU Go or OGS account needed. |
| `cargo test --locked -p goban-core --test clock correspondence_wakes_exactly_when_the_visible_bucket_changes` | Jump through a three-day clock in fake time. Check refresh at day, hour, minute and second display boundaries, and no further timer wake once the clock reaches zero. |
| `make acceptance` | Run the correspondence and tap-to-play checks, then play full 9×9, 13×13 and 19×19 games between two offscreen Qt clients with GNU Go choosing both sides. Before the 19×19 resume, switch one client from offline 9×9 to remote GTP 13×13 and back to offline 9×9 without restarting. No traffic to OGS. |
| `make acceptance-beta` | Compare a finished public game on OGS beta via guest REST and WebSocket, then play the recorded moves through both clients locally. No account or remote game actions. |
| `make screenshots` | Offscreen native host, fake time, 1404×1872 captures in `dist/screenshots/`: `midgame.png`, `byoyomi.png`, `reconnect.png`, `confirm-pass.png`, `scoring.png`. |
| `make profile` | macOS only: same 120-second simulation, then a five-second real-time offline sample with a running clock. |
| `make example` | Upstream Rust example, button to reply and exit. |
| `make emulator` | Stage and launch the native practice package in upstream AppLoad. `GOBAN_SMOKE=1 make emulator` drives pass → scoring → unload offscreen. |
| `make linux-smoke` | Docker Linux builds the example and Goban; runs both inside AppLoad without external networking. Requires Docker with BuildKit. |
| `make package-rm2` | Cross-build, verify the packaged UI and ARM executables, and write `goban.tar.gz` and `SHA256SUMS` under `dist/rm2/`. |
| `make package-rm2-release` | Run the same checks and require a public `OGS_CLIENT_ID` in the environment. |

### Quality checks on macOS and Ubuntu

Use Rust 1.100.0 with `rustfmt` and `clippy`, uv 0.13.5 and the Qt build prerequisites above. Use the Ubuntu setup below on Linux. On macOS, from the checkout root:

```sh
export RUSTUP_TOOLCHAIN=1.100.0
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rustfmt,clippy
make bootstrap
make quality-tools
make quality
```

`make quality-tools` syncs a Python 3.12 environment in `.work/quality` from `scripts/quality-requirements.txt`. Rerun it after tool updates. It includes Pyright 1.1.414 with Node 22.20.0, Ruff 0.14.5, ShellCheck 0.11.0 and Qt 6.9.3’s `qmllint`. The linter uses the same Qt metadata on both hosts; builds and tests still use the native Qt (6.9.3 on macOS, 6.4.2 on Ubuntu). No separate system Node or QML lint installation is required.

`make quality` checks new as well as tracked sources. Run it before submitting changes. It checks all Rust targets both with and without `acceptance`, runs the overflow test under `--release` and rebuilds the C++ host and test drivers with warnings treated as errors on GCC and Clang. It does not install missing tools or contact OGS.

### Headless checks on Ubuntu 24.04 (x86-64)

Run from a fresh checkout, with Ubuntu's `universe` apt component enabled. The same setup works in a local Linux shell or an `ubuntu-24.04` Actions job. No display server, `.env` file or OGS account is needed.

```sh
bash scripts/setup-ubuntu.sh
# GNU Go installs into /usr/games, which may not be on a CI shell's PATH.
export PATH="/usr/games:$PATH"

# Fresh tool installations, kept in the checkout. Skip installers if already available.
mkdir -p .work
export CARGO_HOME="$PWD/.work/cargo" RUSTUP_HOME="$PWD/.work/rustup"
curl -fsSLo .work/rustup-init.sh https://sh.rustup.rs
sh .work/rustup-init.sh -y --no-modify-path --profile minimal --component rustfmt,clippy --default-toolchain 1.100.0
curl -fsSLo .work/uv-install.sh https://astral.sh/uv/0.13.5/install.sh
UV_UNMANAGED_INSTALL="$PWD/.work/bin" sh .work/uv-install.sh
export PATH="$CARGO_HOME/bin:$PWD/.work/bin:$PATH"
export UV_CACHE_DIR="$PWD/.work/uv-cache"

unset DISPLAY WAYLAND_DISPLAY OGS_CLIENT_ID
make bootstrap
make quality-tools
make quality
make test
make acceptance-board
make acceptance-correspondence
make test-release-eligibility test-release-draft
```

`bootstrap` fetches AppLoad at the commit pinned in `scripts/bootstrap.sh` and detects Ubuntu's Qt 6 with `qmake6`. Cargo uses the checked-in `Cargo.lock`; uv installs the pinned WebSocket dependency for correspondence. Allow network access for the first dependency downloads. The checks select Qt's real offscreen platform and software scene graph, use disposable account and settings directories, and do not contact OGS. Board acceptance uses GNU Go on all three sizes; correspondence uses only loopback HTTP and WebSocket peers. See `dist/screenshots/signin.png` and `dist/acceptance-correspondence/result.json` for artifacts.

This exercises the native Qt host, not upstream AppLoad's Linux emulator or the tablet.

The required GitHub Actions job is **Ubuntu checks** in **Checks**. It runs `make quality` and the four test commands above on pull requests and `main` pushes using `ubuntu-24.04`. The draft workflow reruns those checks on the exact commit behind an eligible tag before packaging. No macOS runner is needed. Full game acceptance is a separate workflow, not a release gate.

### Manual release procedure (maintainers)

1. Confirm **Ubuntu checks** passed for the reviewed commit on `origin/main`. Before tagging, confirm the repository Actions variable `OGS_CLIENT_ID` is set to Goban's public OAuth client ID, with the phone-pairing redirect registered. It is not a client secret. Only the package job receives it. If it is missing or blank, release packaging fails without making a draft; configure the variable and rerun the failed jobs on the original tag event. Do not substitute an offline package.
2. Push one **new** version tag for the reviewed commit. Examples: `v0.1.0-rc.1` (prerelease) and `v0.1.0` (regular release). The workflow definition comes from the tagged revision, so only trusted maintainers should push version tags. For example, once you have fetched `main` and confirmed `origin/main` is the intended commit:

   ```sh
   git fetch origin
   git tag -a v0.1.0-rc.1 origin/main -m "Goban v0.1.0-rc.1"
   git push origin refs/tags/v0.1.0-rc.1
   ```

   The commit must be reachable from `origin/main` and strictly ahead of every commit on that history that already has a release, prerelease or draft. Deduplication compares commits, not tag spellings: a second tag on the same commit cannot create a second release. This includes trying the final version tag on a commit already used for an RC. An ordinary push to `main`, an old tag, or a tag update is not a release trigger.
3. In **Actions → Draft reMarkable 2 release**, check eligibility, the required checks, ARMv7 packaging and the draft job. The writer serializes across tags and rechecks the tag and commit against the release inventory, including drafts. It may create one draft or finish uploading to the matching automation draft; it never creates a tag or publishes. Do not edit the draft while the writer is running, or move or delete release tags.
4. In GitHub Releases, open the draft as a maintainer. Check the version tag, pinned commit and prerelease flag, and review the generated change notes, installation instructions and compatibility limits. Download both assets from the draft and follow the [checksum, extraction and layout checks](#install-on-remarkable-2). Confirm the package job was the successful OGS-enabled build for that commit; host checks do not prove tablet behavior or OGS sign-in. Only then publish the draft manually in GitHub. If anything is wrong, leave it unpublished.

#### Retry and recovery

- **Checks or packaging failed:** Inspect the first failed step. For a transient error or corrected repository configuration, rerun failed jobs on the original event. If source needs fixing, land and check a new commit and use a new version tag; do not retarget the old tag.
- **Draft upload interrupted:** Rerun failed jobs to reuse the original package artifact. Recovery checks the automation draft's pinned commit and checksum and verifies any existing uploaded assets without replacing them. If GitHub left an incomplete `starter` asset, wait for the writer to stop, confirm you have the matching draft, remove only the incomplete asset, then rerun the failed jobs. If the artifact expired or checksums differ, stop for maintainer review; do not overwrite assets, publish a partial draft, or push an alias tag to bypass the check.
- **Eligibility refused:** Read the `decision` and `reason` in the run log. `skip` creates nothing; `recover` refers to an existing matching draft, not a new release. `error` stops when the history or release inventory cannot be verified. A mutable historical release tag needs a matching full commit pin; an immutable release can use its protected tag. An untagged draft needs a full commit pin, and a missing published tag blocks the check. Do not resolve a mutable branch name to guess a historical commit.

### Automated game acceptance

In GitHub Actions, **Full game acceptance** runs nightly at 04:23 UTC. To
run it on demand, open **Actions → Full game acceptance → Run workflow**
and choose the branch to test. It runs `make acceptance`, `make acceptance-offline`
and `make acceptance-remote` in separate `ubuntu-24.04` jobs, without a GPU or
OGS account. After the Ubuntu setup above, the same Make targets reproduce
them locally (`acceptance-remote` also needs the KataGo setup below). If a suite fails, its synthetic failure
screenshots and any result JSON are retained for three days. This workflow
does not publish releases or create tags.

Install `gnugo` (tested with GNU Go 3.8) and `uv` in addition to the Mac build tools (`brew install gnugo uv`). Run the acceptance targets separately. None loads `.env` or uses your OGS sign-in. `acceptance-offline` and `acceptance-remote` run the normal app with isolated settings. The OGS protocol tests use `uv` for the pinned WebSocket dependency and an acceptance build that connects only to loopback and cannot run in live mode.

For `make acceptance-remote`, use Python 3.11+. On macOS, install Homebrew KataGo as above. On Ubuntu 24.04 x86-64, after the headless setup, run:

```sh
sudo apt-get install --no-install-recommends squashfs-tools libzip4t64
python3 scripts/katago.py --setup
python3 -B tests/katago_smoke.py
make acceptance-remote
```

`--setup` does not open a socket. It downloads the pinned KataGo Eigen CPU release, its GTP config, a small regular network and HumanSL into `.work/katago/` (about 150 MB of downloads). It extracts the executable from the release AppImage so no FUSE mount is needed. The launcher verifies SHA-256 on download and on reuse; a warm cache needs no network. If a cached file fails verification, remove the reported file and rerun setup. No GPU or Homebrew is needed on Ubuntu, and the Goban package does not include these assets. The GTP smoke check uses the same loopback launcher as remote acceptance, without Qt or GNU Go.

The remote test uses the real launcher on `127.0.0.1` with a one-visit search budget. A relay reads back KataGo’s settings, holds replies while the driver checks every rendered intersection against GNU Go, and drops replies to force automatic and manual reconnection on each size. The driver counts AGA area independently using KataGo’s dead stones, checks territory marks, totals and result, then relaunches to verify saved settings, including after an injected size refusal. HumanSL opening checks demonstrate legal play, not fidelity to a rank or era.

`make acceptance` and `make acceptance-beta` each launch two native Qt windows offscreen, each with its own Rust process. The driver clicks sign-in, Resume, board intersections, Play, Pass, Accept score and Lobby. A local WebSocket peer checks the outgoing OGS commands and drops the fifth move's reply and broadcast to the sender. The clients withdraw one undo request, decline a two-move request and accept another request. GNU Go rolls back the move (a capture in self-play), then the driver checks both restored boards before replaying it.

Before every turn the test checks all intersections (361 on 19×19) and the last-move marker against GNU Go. The same-process sequence starts with old settings that have no engine sizes, checks the remembered sizes independently, and leaves a preview or scored territory before switching. It verifies that the new board fits the 1404×1872 viewport, renders only the new game, and maps taps to the new grid. Both clients must show the visible result and exit cleanly. See `dist/acceptance/{9,13,19}/` or `dist/acceptance-beta/` for screenshots and `moves.jsonl`; the top-level `result.json` is written only on success.

The [beta game](https://beta.online-go.com/game/10399) is a completed Chinese-rules blitz game. Replay uses its moves, removal proposal and outcome with local identities and a supported live clock. This is **not** a new game on OGS. Neither test verifies real OAuth, matchmaking, physical tablet input or E Ink. [OGS requires separate moderator-approved bot accounts even on beta](https://github.com/online-go/gtp2ogs#connecting-to-the-beta-server); never connect this driver to a human account.

## Integrated OGS build checks

- **Synthetic host and loopback:** `make acceptance-correspondence` checked 16 board positions across all three sizes, including recovery after a lost reply both when the server kept the move and when it did not. The three-day timer sample jumped through display boundaries in fake time. It checks display scheduling, not battery life.
- **Local reMarkable 2 package:** `make package-rm2` passed the resource, ARM executable and archive checks. The packaged UI contains both OGS flows. The checked archive had no OGS client ID embedded and was not installed.

## Earlier verification · 2026-12-20

- **Offline GNU Go — passed on Mac and under ARM emulation.** `make acceptance-offline` verified the rendered setup, both colors, undo, score edits, resumption, result and remembered level. With networking disabled, the packaged ARM backend played GNU Go via AppLoad IPC at levels 0, 3 and 10. Physical move latency and battery use are unmeasured.

- **Mac host — passed.** macOS 27.0.1 arm64, Xcode 27.3, Apple Clang 21, Make 3.81, Rust/Cargo 1.100.0, Qt 6.9.3, uv 0.13.5. Native `dev` and `live` windows launched and exited with their backends. 30 Rust tests and four QML test functions passed, including a loopback match through scoring and the lobby. The native probe checked corners at 1:1 and 1:2, dragging off, capture, overtime, offline lockout and scoring. `Cargo.lock` pins Tokio 1.54.2, serde 1.0.230, reqwest 0.12.28, tokio-tungstenite 0.28.0 and rustls 0.23.49.
- **Paint budget — passed.** In 120 simulated seconds: 122 timer wakes, 122 clock text changes including period transitions, zero extra grid paints and zero stone changes. Five real seconds offscreen: five clock changes, zero extra grid paints; Qt 0.049% CPU / 6 interrupt wakes, Rust 0.014% / 11; zero package-idle wakes for both (`proc_pid_rusage`, Mach ticks). These short samples vary and say nothing about physical E Ink damage regions or battery runtime.
- **AppLoad — passed separately.** [Pinned source](https://github.com/asivery/rm-appload/tree/df974a6d641f37492df04013c53df2e5d6403488). Mac's unmodified build failed in `qyieldcpu.h:36` with `implicitly declaring library function '__yield'`. On arm64 the build includes `arm_acle.h`. The Mac emulator copy uses Unix streams with `MSG_WAITALL`, matching Darwin socket layout in the example, corrects `strdup` disposal, skips external QTFB startup and uses Basic controls (offscreen native style crashed). The standalone Qt host also uses streams. In Docker 29.9.2, Debian 12 ARM64 / Qt 6.4.2 used the original Linux `SOCK_SEQPACKET` header and payload records. The Linux build omits a newer QTFB focus API and indexes the QML application list for Qt 6.4. Both emulators produced `Backend responds to message Hello` and Goban play → pass → scoring → normal backend exit 0. Harness changes stay outside the pinned checkout.
- **Earlier ARM package and offline tablet launch — passed.** Host loaded the packaged UI. On reMarkable 2 firmware 3.29.1.0 with AppLoad 0.6.0, **Offline game → White → Start game** opened the board and GNU Go played the first stone. This was not a tablet test of the two OGS flows.
- **Earlier OGS sign-in — partial.** Mac browser sign-in reached the authenticated lobby. No automated account queue, move, resignation or score acceptance was performed. The optional private unrated board-size tests were skipped and are not a prerequisite for the loopback or package checks.

**Still to check with a real account and tablet:** Phone pairing, live resumption and rated matchmaking, correspondence list changes and play on a human account, scoring through the OGS result, physical marker and touch precision, Wi-Fi continuity after sleep, E Ink refresh and ghosting, and battery use. Loopback acceptance and a checked ARM package do not verify any of these.

Protocol references: [developer hub](https://docs.online-go.com/), [OAuth](https://docs.online-go.com/oauth2.html), [raw WebSocket envelopes](https://docs.online-go.com/goban/modules/protocol.html), [commands](https://docs.online-go.com/goban/interfaces/protocol.ClientToServer.html), [events](https://docs.online-go.com/goban/interfaces/protocol.ServerToClient.html), [automatch fields](https://docs.online-go.com/goban/interfaces/protocol.AutomatchPreferences.html), [Goban reference](https://github.com/online-go/goban/tree/e9ef35b955f94ffa8c55693a5133d931834cb99f), [Quick Match and time presets](https://github.com/online-go/online-go.com/tree/2675e20a97fc9afc549b352a28f76a0570ae13ee/src/views/Play). Socket routes: `wss://wsp.online-go.com/` and `wss://wss.online-go.com/`. Coordinates run `aa` to `ss` from the upper left; pass is `..` or packed `[-1,-1]`. Bank and period durations are seconds; network timestamps are milliseconds.

## License

Goban is licensed under the [MIT License](LICENSE). Third-party software retains its own licenses. Both downloaded and locally built tablet packages run [GNU Go](https://www.gnu.org/software/gnugo/) as a separate executable under GPL-3.0-or-later. Its corresponding source archive, build script and notices are included in `goban/gnugo-3.8/`; no separate source download is needed.
