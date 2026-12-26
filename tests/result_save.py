"""Save finished games through native Qt; all peers and records are local."""

from __future__ import annotations

import asyncio
import json
import time
from typing import TYPE_CHECKING

from acceptance import check, connection_handler
from correspondence import UNTIMED, game_template, snapshot

if TYPE_CHECKING:
    from asyncio import StreamReader, StreamWriter
    from pathlib import Path

    from acceptance import Client, Launch
    from correspondence import PartialGame

SAVE = "Save game"
REVIEW = "Review game"
HIDDEN = [SAVE, REVIEW]


def records(data: Path) -> set[Path]:
    return set((data / "library").glob("*.sgf"))


async def save(client: Client, data: Path, text: str, exit_label: str, photo: str) -> Path:
    before = records(data)
    await client.ui("result", label=SAVE, text=text, exit=exit_label, absentLabels=[REVIEW])
    await client.ui("button", label=SAVE)
    await client.ui(
        "result", label=REVIEW, text=text, exit=exit_label, absentLabels=[SAVE], photo=photo
    )
    after = records(data)
    check(before <= after and len(after - before) == 1, "save must add exactly one SGF")
    return (after - before).pop()


async def review(
    client: Client,
    *,
    ply: int,
    last: int,
    stones: str,
    message: str,
    photo: str,
    connected: bool = False,
) -> None:
    await client.ui("button", label=REVIEW)
    await client.ui("review", ply=ply, last=last, stones=stones, message=message, photo=photo)
    await client.ui("inspect", label="Pass", absentLabels=[*HIDDEN, "Play", "Resign"])
    await client.ui("gesture", phase="press", point=40, preview=40)
    if connected:
        await client.ws.send(json.dumps(["active_game", {"id": 42, "phase": "finished"}]))
    await client.ui("gesture", phase="release", point=40, afterReviewStatus=connected)
    await client.ui(
        "review",
        ply=ply + 1,
        last=40,
        stones=stones[:40] + ("2" if ply % 2 else "1") + stones[41:],
        message="Last: White E5" if ply % 2 else "Last: Black E5",
    )
    await client.ui("review", step="Discard", ply=ply, last=last, stones=stones, message=message)
    await client.ui("button", label="Back to library")
    await client.ui("inspect", screen="library", label="Back to main lobby")


async def exercise_result_save(launch: Launch, data: Path) -> None:
    # The backend reads these settings at startup, before the first UI action.
    data.mkdir()
    (data / "gnugo-level").write_text("0\n")
    (data / "preferences.json").write_text('{"tap-to-play":true,"show-coordinates":true}')
    async with launch(7, 9) as client:
        await exercise_engines(client, data)
    await exercise_ogs(launch, data)


async def exercise_engines(client: Client, data: Path) -> None:
    ui = client.ui
    for saved in (True, False):
        await ui("button", label="Offline game")
        await ui("button", label="9×9")
        await ui("button", label="Start game")
        await ui("board", ply=0, stones="0" * 81, mine=True, absentLabels=HIDDEN)
        await ui("resign")
        result = "White wins · Resignation"
        if saved:
            # An ordinary file at the library path fails even as root.
            library = data / "library"
            library.write_text("blocked")
            await ui("button", label=SAVE)
            await ui(
                "inspect",
                screen="result",
                text="Could not save this game. Try again.",
                controls={SAVE: True, "Lobby": True},
                absentLabels=[REVIEW],
            )
            library.unlink()
            path = await save(client, data, result, "Lobby", "gnugo-saved")
            check("SO[Goban Offline]" in path.read_text(), "wrong GNU Go source")
            await review(
                client,
                ply=0,
                last=-1,
                stones="0" * 81,
                message="Start position",
                photo="gnugo-review",
            )
            await ui("button", label="Back to main lobby")
        else:
            await ui("result", label=SAVE, text=result, exit="Lobby", absentLabels=[REVIEW])
            await ui("button", label="Lobby")
            await ui("inspect", screen="signin")
            check(len(records(data)) == 1, "Lobby saved an untouched result")

    async def peer(reader: StreamReader, writer: StreamWriter) -> None:
        try:
            for command, reply in (
                ("name", "Loopback GTP"),
                ("list_commands", "genmove\nplay\nundo\nfinal_status_list"),
                ("boardsize 9", ""),
                ("clear_board", ""),
                ("komi 7.5", ""),
                ("play b A9", ""),
                ("genmove w", "pass"),
                ("play b pass", ""),
                ("final_status_list dead", ""),
            ):
                actual = (await reader.readline()).decode().strip()
                check(actual == command, f"expected GTP {command!r}, got {actual!r}")
                writer.write(f"= {reply}\n\n".encode())
                await writer.drain()
            check(not await reader.readline(), "unexpected GTP command after scoring")
        finally:
            writer.close()
            await writer.wait_closed()

    async with (
        asyncio.TaskGroup() as tasks,
        await asyncio.start_server(connection_handler(tasks, peer), "127.0.0.1", 0) as server,
    ):
        port = server.sockets[0].getsockname()[1]
        await ui("remote", port=str(port), name="Loopback GTP", color=1, tap=["9×9"])
        await ui("board", ply=0, stones="0" * 81, mine=True, absentLabels=HIDDEN)
        await ui("gesture", point=0)
        stones = "1" + "0" * 80
        await ui("board", ply=2, last=-1, stones=stones, mine=True)
        await ui("move", point=-1)
        await ui(
            "inspect",
            screen="scoring",
            label="Accept score",
            text="J",
            absentLabels=HIDDEN,
            photo="remote-scoring",
        )
        await ui("button", label="Accept score")
        await ui("inspect", screen="result", text="J")
        path = await save(client, data, "Black wins · 73.5 points", "Lobby", "remote-saved")
        check("SO[Goban Remote]" in path.read_text(), "wrong GTP source")
        await review(
            client, ply=3, last=-1, stones=stones, message="Last: Black pass", photo="remote-review"
        )
        await ui("quit")
    print("PASS GNU Go and loopback GTP: result-only save, retry, exit and direct review")


async def exercise_ogs(launch: Launch, data: Path) -> None:
    for daily in (False, True):
        games: dict[int, PartialGame] = {}
        fixture = game_template()
        for number, name in ((42, "Cedar"), (43, "Maple")):
            games[number] = {
                **fixture,
                "game_id": number,
                "width": 9,
                "height": 9,
                "moves": ["aa"],
                "players": {**fixture["players"], "white": {"id": 9, "username": name}},
                "clock": {
                    **fixture["clock"],
                    "game_id": number,
                    "current_player": 9,
                    "last_move": time.time_ns() // 1_000_000,
                },
            }
            if daily:
                games[number]["time_control"] = UNTIMED
                games[number].pop("clock")

        mode = "correspondence" if daily else "live"
        exit_label = "Back to games" if daily else "Lobby"
        async with launch(7, 9, snapshot(games)) as client:
            ui = client.ui
            await ui("button", label="Sign in with OGS")
            await client.expect("automatch/list", {}, ack=False)

            async def emit(game_id: int, kind: str, payload: object) -> None:
                await client.ws.send(json.dumps([f"game/{game_id}/{kind}", payload]))

            for number, name in ((42, "Cedar"), (43, "Maple")):
                # A valid, padded margin exercises long result layout on both boards.
                outcome = "0" * 32 + "3.5 points" if number == 42 else "Stone Removal Timeout"
                text = "Black wins · " + outcome
                await ui("open" if daily else "resume", opponent=name)
                connect = {"game_id": number, "chat": False}
                await client.expect("game/connect", connect)
                await emit(number, "gamedata", games[number])
                await ui("inspect", screen="play", absentLabels=HIDDEN)
                await emit(number, "phase", "stone removal")
                await ui("inspect", screen="scoring", label="Accept score", absentLabels=HIDDEN)
                await ui("button", label="Accept score")
                await client.expect(
                    "game/removed_stones/accept",
                    {"game_id": number, "stones": "", "strict_seki_mode": False},
                )
                await emit(number, "phase", "finished")
                await client.expect("game/connect", connect)
                await ui(
                    "inspect",
                    screen="scoring",
                    text="Action unconfirmed. Waiting for the OGS position; nothing will be resent.",
                    absentLabels=HIDDEN,
                )
                final = dict(games[number], phase="finished", winner=7, outcome=outcome)
                await emit(number, "gamedata", final)
                if not daily:
                    for game_id, notice in ((999, "other-game"), (number, "shown-game")):
                        await client.ws.send(
                            json.dumps(
                                [
                                    "notification",
                                    {"game_id": game_id, "id": notice, "type": "gameEnded"},
                                ]
                            )
                        )
                    await client.expect(
                        "notification/delete", {"notification_id": "shown-game"}, ack=False
                    )
                before = records(data)
                if number == 42:
                    await ui(
                        "result", label=SAVE, text=text, exit=exit_label, photo=f"{mode}-result"
                    )
                    await ui("button", label=exit_label)
                    await client.expect("game/disconnect", {"game_id": number}, ack=False)
                    await ui("inspect", screen="lobby")
                    check(records(data) == before, f"{exit_label} saved an untouched result")
                    continue

                path = (
                    await save(client, data, text, exit_label, f"{mode}-saved")
                    if not daily
                    else data / "library" / "ogs-43.sgf"
                )
                if daily:
                    # An OGS game has one stable ID across board sessions and speeds.
                    await ui("button", label=SAVE)
                    await ui(
                        "result", label=REVIEW, text=text, exit=exit_label, photo=f"{mode}-saved"
                    )
                    check(records(data) == before, "saving the same OGS ID made another entry")
                sgf = path.read_text()
                check(path.name == "ogs-43.sgf" and "XOGSID[43]" in sgf, "wrong OGS ID")
                await emit(number, "gamedata", final)
                await ui("result", label=REVIEW, text=text, exit=exit_label)
                if not daily:
                    path.unlink()
                    await ui("button", label=REVIEW)
                    await ui(
                        "inspect",
                        screen="result",
                        label=REVIEW,
                        text="Could not open this game. Try again or choose another game.",
                    )
                    path.write_text(sgf)
                # The decoy comes immediately before the real game in the list and
                # has identical visible metadata but a different last move.
                (path.parent / "ogs-41.sgf").write_text(
                    sgf.replace("XOGSID[43]", "XOGSID[41]").replace(";B[aa]", ";B[bb]")
                )
                await review(
                    client,
                    ply=1,
                    last=0,
                    stones="1" + "0" * 80,
                    message="Last: Black A9",
                    photo=f"{mode}-review",
                    connected=True,
                )
                await client.expect("game/disconnect", {"game_id": number}, ack=False)
                try:
                    extra = await asyncio.wait_for(client.commands.get(), 0.12)
                except TimeoutError:
                    pass
                else:
                    raise RuntimeError(f"save or review sent an unexpected OGS command: {extra}")
                check(path.read_text() == sgf, "review changed the original record")
            await ui("quit")
        print(f"PASS OGS {mode}: official result, exit, exact saved ID and read-only review")
