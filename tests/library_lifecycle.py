"""Save real results, edit saved games, then reopen and delete them offline."""

from __future__ import annotations

import asyncio
import json
import os
import shutil
import time
from contextlib import asynccontextmanager
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import TYPE_CHECKING

from acceptance import Client, check, connection_handler, decode, gtp_vertex, process
from correspondence import UNTIMED, game_template, snapshot
from result_save import REVIEW, records, save

if TYPE_CHECKING:
    from asyncio import StreamReader, StreamWriter
    from collections.abc import AsyncGenerator
    from pathlib import Path

    from acceptance import Launch
    from correspondence import PartialGame


@dataclass(frozen=True)
class Game:
    name: str
    size: int
    source: str
    white: str
    date: str
    result: str
    moves: tuple[str, ...] = ()
    black: str = "You"

    @property
    def size_label(self) -> str:
        return f"{self.size}×{self.size}"

    async def position(
        self,
        client: Client,
        moves: tuple[str, ...],
        *,
        marks: dict[int, str] | None = None,
        markers: dict[int, str] | None = None,
        photo: str | None = None,
    ) -> None:
        cells = ["0"] * (self.size**2)
        last, message = -1, "Start position"
        for i, move in enumerate(moves):
            side = "White" if i % 2 else "Black"
            last = -1 if move == "pass" else decode(move, self.size)
            if last >= 0:
                cells[last] = str(1 + i % 2)
            message = f"Last: {side} {gtp_vertex(last, self.size) if last >= 0 else 'pass'}"
        await client.ui(
            "review",
            size=self.size,
            ply=len(moves),
            last=last,
            stones="".join(cells),
            message=message,
            annotations=marks or {},
            markers=markers or {},
            absentLabels=["Play", "Resign", "Reconnect"],
            **({"photo": photo} if photo else {}),
        )

    async def played(self, client: Client) -> None:
        await client.ui("inspect", text=f"REVIEW   /   {self.size_label}   /   {self.result}")
        await client.ui("inspect", text=f"Move {len(self.moves)} / {len(self.moves)}")
        await self.position(client, self.moves)


def engine_trace(data: Path) -> dict[str, str]:
    gnugo = shutil.which("gnugo")
    assert gnugo is not None
    wrapper = data / "gnugo"
    # Forward all GTP input unchanged to real GNU Go and audit it through EOF.
    wrapper.write_text(
        '#!/bin/sh\nprintf "start\\n" >>"$GOBAN_GTP_TRACE"\n'
        'tee -a "$GOBAN_GTP_TRACE" | "$GOBAN_REAL_GNUGO" "$@"\n'
    )
    wrapper.chmod(0o700)
    return {
        "PATH": f"{data}{os.pathsep}{os.environ['PATH']}",
        "GOBAN_REAL_GNUGO": gnugo,
        "GOBAN_GTP_TRACE": str(data / "gnugo.log"),
    }


@asynccontextmanager
async def local_host(
    data: Path, directory: Path, name: str, trace: dict[str, str]
) -> AsyncGenerator[Client, None]:
    # The acceptance backend has no real OGS routes. Port zero disables even loopback login.
    directory = directory / name
    directory.mkdir(parents=True, exist_ok=True)
    async with process(
        ".work/host/goban-host",
        "acceptance",
        ".work/acceptance",
        GOBAN_TEST_DIR=str(directory),
        GOBAN_TEST_PLAYER="7",
        GOBAN_TEST_PORT="0",
        GOBAN_TEST_OVERVIEW_PORT="0",
        GOBAN_TEST_SCENARIO="live",
        GOBAN_TEST_NOW="",
        GOBAN_OFFLINE_DIR=str(data),
        **trace,
    ) as device:
        client = Client(device)
        yield client
        await client.ui("quit")


async def save_and_open(
    client: Client, data: Path, game: Game, text: str, exit_label: str = "Lobby"
) -> Path:
    path = await save(client, data, text, exit_label, f"{game.name}-saved")
    await client.ui("button", label=REVIEW)
    await game.played(client)
    return path


async def try_engine_review(client: Client, game: Game) -> None:
    await client.ui("gesture", size=game.size, point=decode("dd", game.size))
    await game.position(client, (*game.moves, "dd"))
    await client.ui("button", label="Discard")
    await game.played(client)


async def save_engines(data: Path, directory: Path, trace: dict[str, str]) -> dict[Game, Path]:
    async def peer(reader: StreamReader, writer: StreamWriter) -> None:
        try:
            for command, reply in (
                ("name", "Loopback GTP"),
                ("list_commands", "genmove\nplay\nundo\nfinal_status_list"),
                ("boardsize 13", ""),
                ("clear_board", ""),
                ("komi 7.5", ""),
                ("play b A13", ""),
                ("genmove w", "pass"),
            ):
                actual = (await reader.readline()).decode().strip()
                check(actual == command, f"expected GTP {command!r}, got {actual!r}")
                writer.write(f"= {reply}\n\n".encode())
                await writer.drain()
            extra = await reader.readline()
            check(not extra, f"GTP received a command after play: {extra!r}")
        finally:
            writer.close()
            await writer.wait_closed()

    result = "White wins · Resignation"
    async with local_host(data, directory, "engines", trace) as client:
        ui = client.ui
        offline = Game("gnugo", 9, "Offline", "GNU Go", datetime.now(UTC).date().isoformat(), "W+R")
        await ui("button", label="Offline game")
        await ui("button", label=offline.size_label)
        await ui("button", label="Start game")
        await ui("board", size=9, ply=0, stones="0" * 81, mine=True)
        await ui("resign")
        offline_path = await save_and_open(client, data, offline, result)
        await try_engine_review(client, offline)
    async with (
        asyncio.TaskGroup() as tasks,
        await asyncio.start_server(connection_handler(tasks, peer), "127.0.0.1", 0) as server,
        local_host(data, directory, "remote", trace) as client,
    ):
        remote = Game(
            "gtp",
            13,
            "Remote engine",
            "Loopback GTP",
            datetime.now(UTC).date().isoformat(),
            "W+R",
            ("aa", "pass"),
        )
        ui = client.ui
        port = server.sockets[0].getsockname()[1]
        await ui(
            "remote", size=13, port=str(port), name=remote.white, color=1, tap=[remote.size_label]
        )
        await ui("gesture", size=13, point=0)
        await ui("board", size=13, ply=2, last=-1, stones="1" + "0" * 168, mine=True)
        await ui("resign")
        remote_path = await save_and_open(client, data, remote, result)
        await try_engine_review(client, remote)
    return {offline: offline_path, remote: remote_path}


def comment(game: Game, line: str) -> str:
    return f"{game.name}: {line}"


async def annotate(client: Client, size: int, marks: dict[int, str], note: str) -> None:
    ui = client.ui
    await ui("button", label="Annotate")
    for point, mark in marks.items():
        await ui("button", label=mark.capitalize())
        await ui("gesture", size=size, point=point)
    await ui("button", label="Edit comment")
    await ui("comment", insert=note, text=note)
    await ui("button", label="Done")
    await ui("button", label="Save")
    await ui("inspect", label="Read comment", text=note)


async def edited_lines(client: Client, game: Game, *, edit: bool = False) -> None:
    ui = client.ui
    fork = game.moves[:-1]
    branch = (*fork, "dd")
    alternate = decode(branch[-1], game.size)
    actual = decode(game.moves[-1], game.size)
    branch_marks = {alternate: "triangle", decode("ee", game.size): "square"}
    main_marks = {actual: "circle"}
    await ui("button", label="Previous")
    await game.position(client, fork, markers={} if edit else {actual: "A", alternate: "B"})
    await ui("gesture", size=game.size, point=alternate)
    if edit:
        await game.position(client, branch)
        await ui("button", label="Save variation")
        await annotate(client, game.size, branch_marks, comment(game, "variation"))
    await ui("inspect", text=f"VARIATION   /   {game.size_label}   /   {game.result}")
    await ui("inspect", text=comment(game, "variation"), absentLabels=["Save variation"])
    await game.position(
        client, branch, marks=branch_marks, photo=None if edit else f"{game.name}-reopened-branch"
    )
    await ui("button", label="Return to main line")
    # The return jumps to the fork, not to the end of actual play.
    await game.position(client, fork, markers={actual: "A", alternate: "B"})
    await ui("button", label="Next: A")
    if edit:
        await annotate(client, game.size, main_marks, comment(game, "played line"))
    await ui("inspect", text=f"REVIEW   /   {game.size_label}   /   {game.result}")
    await ui("inspect", text=comment(game, "played line"))
    await game.position(
        client, game.moves, marks=main_marks, photo=None if edit else f"{game.name}-reopened-played"
    )


async def save_ogs(launch: Launch, data: Path, *, daily: bool) -> tuple[Game, Path]:
    number, size, name, opponent, date, moves = (
        (43, 9, "correspondence", "Maple", "2020-01-02", ("bb", "cc"))
        if daily
        else (42, 19, "live", "Cedar", "2020-01-01", ("aa", "cc"))
    )
    game = Game(name, size, "OGS", f"{opponent} [1d]", date, "B+3.5", moves, "Jun [17k]")
    fixture = game_template()
    active: PartialGame = {
        **fixture,
        "game_id": number,
        "width": size,
        "height": size,
        "moves": list(moves),
        "players": {
            "black": {"id": 7, "username": "Jun", "rank": 13},
            "white": {"id": 9, "username": opponent, "rank": 30},
        },
        "time_control": UNTIMED if daily else fixture["time_control"],
        "clock": {**fixture["clock"], "game_id": number, "last_move": time.time_ns() // 1_000_000},
    }
    if daily:
        active.pop("clock")
    async with launch(7, size, snapshot({number: active})) as client:
        ui = client.ui
        await ui("button", label="Sign in with OGS")
        await client.expect("automatch/list", {}, ack=False)
        await ui("open" if daily else "resume", opponent=game.white)
        await client.expect("game/connect", {"game_id": number, "chat": False})
        await client.ws.send(json.dumps([f"game/{number}/gamedata", active]))
        await ui("inspect", screen="play")
        final = dict(active, phase="finished", winner=7, outcome="3.5 points", game_date=date)
        await client.ws.send(json.dumps([f"game/{number}/gamedata", final]))
        path = await save_and_open(
            client, data, game, "Black wins · 3.5 points", "Back to games" if daily else "Lobby"
        )
        check(path.name == f"ogs-{number}.sgf", "saved the wrong OGS game")
        await client.expect("game/disconnect", {"game_id": number}, ack=False)
        await edited_lines(client, game, edit=True)
        await ui("button", label="Back to library")
        await ui("inspect", screen="library", label="Back to main lobby")
        await ui("quit")  # The peer checks for extra commands through socket closure.
    return game, path


async def exercise_sources(launch: Launch, data: Path, directory: Path) -> dict[Game, Path]:
    data.mkdir()
    (data / "gnugo-level").write_text("0\n")
    (data / "preferences.json").write_text('{"tap-to-play":true}')
    saved = await save_engines(data, directory, engine_trace(data))
    for daily in (False, True):
        game, path = await save_ogs(launch, data, daily=daily)
        saved[game] = path
    return saved


async def verify_relaunch(data: Path, directory: Path, saved: dict[Game, Path]) -> None:
    # Match the list's date order, breaking tied local dates by stable record ID.
    games = sorted(saved, key=lambda game: saved[game].stem)
    games.sort(key=lambda game: game.date, reverse=True)
    removed = next(game for game in games if game.name == "live")
    index = games.index(removed)
    contents = {path: path.read_bytes() for path in saved.values()}
    trace = engine_trace(data)

    async def browse(client: Client, entries: list[Game]) -> None:
        ui = client.ui
        await ui("button", label="Game Library")
        for row, game in enumerate(entries):
            await ui(
                "row",
                index=row,
                texts=[
                    game.black,
                    game.white,
                    game.date,
                    game.source,
                    game.size_label,
                    game.result,
                ],
            )
            await ui("open-saved", index=row)
            if game.source == "OGS":
                await ui("inspect", text=f"REVIEW   /   {game.size_label}   /   {game.result}")
                await game.position(
                    client, game.moves, marks={decode(game.moves[-1], game.size): "circle"}
                )
                await edited_lines(client, game)
            else:
                await game.played(client)
            await ui("button", label="Back to library")
        await ui("inspect", absentObjects=[f"gameRow{len(entries)}"])

    async with local_host(data, directory, "offline-reopen", trace) as client:
        await browse(client, games)
        ui = client.ui
        await ui("button", label="Select")
        await ui("inspect", text="0 selected   /   Tap games to select or deselect")
        await ui("open-saved", index=index)
        await ui(
            "inspect", screen="library", text="1 selected   /   Tap games to select or deselect"
        )
        await ui("row", index=index, texts=["✓", removed.white])
        await ui("button", label="Delete")
        await ui("inspect", label="Confirm delete", photo="confirm-delete")
        await ui("button", label="Keep games")
        await ui("inspect", screen="library", label="Delete", absentLabels=["Confirm delete"])
        check(records(data) == contents.keys(), "cancel removed a game")
        check(all(p.read_bytes() == body for p, body in contents.items()), "cancel edited a game")
        await ui("button", label="Delete")
        await ui("button", label="Confirm delete")
        await ui("inspect", text="Deleted 1 saved game.", label="Select")
    del contents[saved[removed]]
    games.remove(removed)
    async with local_host(data, directory, "after-delete", trace) as client:
        await browse(client, games)
    check(records(data) == contents.keys(), "deletion did not remove exactly the selected record")
    check(
        all(p.read_bytes() == body for p, body in contents.items()), "deletion changed a survivor"
    )
    expected = "start\nboardsize 9\nclear_board\nkomi 7.5\n"
    check((data / "gnugo.log").read_text() == expected, "unexpected GNU Go launch or GTP command")
    print(f"PASS library lifecycle: 4 results, 3 sizes, 2 edited games, 1 deletion — {directory}")
