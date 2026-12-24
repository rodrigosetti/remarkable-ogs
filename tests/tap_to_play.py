"""Drive Tap to play through native Qt and loopback OGS/GTP, never an account."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path
from typing import TYPE_CHECKING

from acceptance import check, cross_mode, decode
from correspondence import NOW, UNTIMED, Clock, Game, PartialGame, game_template, snapshot

if TYPE_CHECKING:
    from acceptance import Client, Launch, UiValue


async def exercise_tap_to_play(launch: Launch, settings: Path) -> dict[str, list[str]]:
    live: Game = {
        **game_template(),
        "moves": [],
        "players": {
            "black": {"id": 7, "username": "Black"},
            "white": {"id": 9, "username": "White"},
        },
    }
    live["clock"]["last_move"] = NOW
    resumed: Game = {**live, "initial_state": {"black": "", "white": "abba"}}
    daily: PartialGame = {
        **live,
        "game_id": 43,
        "players": {**live["players"], "white": {"id": 9, "username": "Cedar"}},
        "time_control": UNTIMED,
    }
    daily.pop("clock")

    hidden = ["Play", "Cancel"]
    description = "Lift your finger to play the stone without tapping Play."

    async def quiet(client: Client) -> None:
        try:
            frame = await asyncio.wait_for(client.commands.get(), 0.12)
        except TimeoutError:
            return
        raise RuntimeError(f"unexpected command from board or control: {frame}")

    async def signin(client: Client) -> None:
        await client.ui("button", label="Sign in with OGS")
        await client.expect("automatch/list", {}, ack=False)

    async def resume(client: Client, game: Game) -> None:
        await client.ui("resume", opponent="White")
        await client.expect("game/connect", {"game_id": 42, "chat": False})
        await client.emit("gamedata", game)

    async def gesture(
        client: Client,
        move: str,
        *,
        phase: str = "tap",
        preview: str | None = None,
        **checks: UiValue,
    ) -> None:
        await client.ui(
            "gesture",
            phase=phase,
            point=decode(move),
            preview=decode(preview) if preview else -1,
            **checks,
        )

    async def tap_control(client: Client, label: str) -> None:
        await client.ui("button", label=label)

    async def emit_move(client: Client, move: str) -> None:
        live["moves"].append(move)
        ply = len(live["moves"])
        live["clock"].update(current_player=9 if ply % 2 else 7)
        await client.emit("move", {"move_number": ply, "move": move})
        await client.emit("clock", live["clock"])

    async def board(client: Client, moves: list[str], *, mine: bool, **state: UiValue) -> None:
        stones = ["0"] * 361
        for i, move in enumerate(moves):
            if move != "..":
                stones[decode(move)] = str(1 + i % 2)
        await client.ui(
            "board",
            ply=len(moves),
            mine=mine,
            stones="".join(stones),
            last=decode(moves[-1]) if moves else -1,
            **state,
        )

    # The factory default still previews and requires Play, including on Resume.
    async with launch(7, 19, snapshot({42: live})) as client:
        await tap_control(client, "Settings")
        await client.ui("inspect", text="Live, offline and remote games")
        await client.ui("inspect", text=description, photo="settings-default")
        await client.ui("setting", label="Tap to play", checked=False)
        await tap_control(client, "Back")
        await cross_mode(client, settings)
        await signin(client)
        await resume(client, live)
        await board(client, [], mine=True)
        await client.ui("inspect", controls={"Play": False}, absentLabels=["Cancel"])
        await gesture(client, "cc", preview="cc", controls={"Play": True, "Cancel": True})
        await tap_control(client, "Cancel")
        await gesture(client, "dd", phase="press", preview="dd")
        await gesture(
            client, "..", phase="release", controls={"Play": False}, absentLabels=["Cancel"]
        )
        await quiet(client)
        await gesture(client, "cc", preview="cc", controls={"Play": True})
        await quiet(client)
        await tap_control(client, "Play")
        await client.expect("game/move", {"game_id": 42, "move": "cc"}, ack=False)
        await quiet(client)
        await client.ui("quit")

    live = {**live, "moves": [], "clock": live["clock"].copy()}
    # Existing installations saved this same device-wide key for live games.
    (settings / "preferences.json").write_text('{"tap-to-play":true}\n')
    async with launch(7, 19) as client:
        await tap_control(client, "Settings")
        await client.ui("setting", label="Tap to play", checked=True)
        for checked in (False, True):
            await client.ui(
                "setting",
                label="Tap to play",
                checked=checked,
                toggle=True,
                photo="enabled" if checked else "disabled",
            )
            check(
                json.loads((settings / "preferences.json").read_text())["tap-to-play"] is checked,
                "toggle did not save before leaving Settings",
            )
        await client.ui("setting", label="Auto-advance", checked=True, toggle=True)
        await tap_control(client, "Back")
        await cross_mode(client, settings, saved_offline=9, saved_remote=13, tap_play=True)
        await signin(client)
        await tap_control(client, "Play live")
        await tap_control(client, "Find rated game")
        name, search, _ = await asyncio.wait_for(client.commands.get(), 5)
        check(name == "automatch/find_match", "Quick Match did not start")
        await client.ws.send(
            json.dumps(["automatch/start", {"uuid": search["uuid"], "game_id": 42}])
        )
        await client.expect("game/connect", {"game_id": 42, "chat": False})
        await client.emit("gamedata", live)
        await board(client, [], mine=True)
        await client.ui(
            "inspect",
            controls={"Pass": True, "Resign": True, "Request undo": False},
            absentLabels=hidden,
            photo="new-live",
        )

        await gesture(client, "dd", phase="press", preview="dd", absentLabels=hidden)
        await gesture(client, "..", phase="drag", absentLabels=hidden)
        await gesture(client, "..", phase="release", absentLabels=hidden)
        await quiet(client)
        await gesture(client, "dd", phase="press", preview="dd", absentLabels=hidden)
        await gesture(client, "cc", phase="drag", preview="cc", absentLabels=hidden)
        await quiet(client)
        await gesture(client, "cc", phase="release", absentLabels=hidden)
        await client.expect("game/move", {"game_id": 42, "move": "cc"}, ack=False)
        await board(client, [], mine=False, submitted=True)
        for point in ("cc", "dd", "ee"):
            await gesture(client, point, absentLabels=hidden)
        await quiet(client)

        # The server recorded the move but its reply and broadcast were lost.
        live["moves"].append("cc")
        live["clock"]["current_player"] = 9
        await client.ws.close()
        await client.expect("game/connect", {"game_id": 42, "chat": False})
        await client.ui(
            "inspect",
            text="Action unconfirmed. Waiting for the OGS position; nothing will be resent.",
        )
        await gesture(client, "dd")
        await quiet(client)
        await client.emit("gamedata", live)
        await board(client, ["cc"], mine=False)
        await gesture(client, "dd", absentLabels=hidden)  # Opponent's turn.
        await quiet(client)
        await emit_move(client, "bb")
        await tap_control(client, "Pass")
        await client.ui("inspect", label="Confirm pass")
        await gesture(client, "dd")
        await quiet(client)
        await tap_control(client, "Confirm pass")
        await client.expect("game/move", {"game_id": 42, "move": ".."})
        await emit_move(client, "..")
        await emit_move(client, "..")
        await client.emit("phase", "stone removal")
        await client.ui("inspect", label="Accept score", absentLabels=hidden)
        await gesture(client, "cc")
        await client.expect(
            "game/removed_stones/set", {"game_id": 42, "stones": "cc", "removed": True}
        )
        await quiet(client)
        await client.ui("quit")

    # A new process keeps the preference, but correspondence still requires Play.
    async with launch(7, 19, snapshot({42: resumed, 43: daily})) as client:
        await tap_control(client, "Settings")
        await client.ui("setting", label="Tap to play", checked=True)
        await client.ui("setting", label="Auto-advance", checked=False, toggle=True)
        await tap_control(client, "Back")
        await signin(client)
        await client.ui("open", opponent="Cedar")
        await client.expect("game/connect", {"game_id": 43, "chat": False})
        await client.ws.send(json.dumps(["game/43/gamedata", daily]))
        await client.ui("inspect", label="Pass")
        await gesture(client, "cc", preview="cc", controls={"Play": True, "Cancel": True})
        await quiet(client)
        await tap_control(client, "Play")
        await client.expect("game/move", {"game_id": 43, "move": "cc"})
        await client.ws.send(json.dumps(["game/43/move", {"move_number": 1, "move": "cc"}]))
        await board(client, ["cc"], mine=False)
        await client.ui("back")
        await client.expect("game/disconnect", {"game_id": 43}, ack=False)
        await resume(client, resumed)
        await client.ui(
            "inspect", controls={"Pass": True, "Resign": True}, label="Pass", absentLabels=hidden
        )
        await gesture(client, "ab", absentLabels=hidden)  # Occupied.
        await gesture(client, "aa", absentLabels=hidden)  # Empty but suicidal.
        await client.ui("inspect", text="Suicide is not allowed")
        await quiet(client)
        paused: Clock = {**resumed["clock"], "paused_since": NOW, "pause_control": {"system": True}}
        await client.emit("clock", paused)
        await client.ui("inspect", text="PLAY LOCKED   /   Paused: System")
        await gesture(client, "ee", absentLabels=hidden)
        await quiet(client)
        await client.emit("clock", resumed["clock"])
        await client.ui("inspect", label="Pass")
        await tap_control(client, "Resign")
        await client.ui("inspect", label="Confirm resignation")
        await gesture(client, "ee")
        await quiet(client)
        await tap_control(client, "Keep playing")
        await gesture(client, "ee", absentLabels=hidden)
        await client.expect("game/move", {"game_id": 42, "move": "ee"}, ack=False)
        await client.emit("move", {"move_number": 1, "move": "ee"})
        await client.emit("clock", {**resumed["clock"], "current_player": 9})
        await client.ui("inspect", text="Connected   /   THEIR TURN   /   1 move")
        await quiet(client)
        await tap_control(client, "Resign")
        await client.ui("inspect", label="Confirm resignation")
        await quiet(client)
        await tap_control(client, "Confirm resignation")
        await client.expect("game/resign", {"game_id": 42}, ack=False)
        await quiet(client)
        await client.ui("quit")

    return {
        "live": ["default off", "new", "reconnect", "resumed"],
        "engines": ["GNU Go: preview and release", "loopback GTP: preview and release"],
        "confirmation_modes": ["correspondence"],
    }
