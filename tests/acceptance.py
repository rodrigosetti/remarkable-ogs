# /// script
# requires-python = ">=3.11"
# dependencies = ["websockets==15.0.1"]
# ///
"""Native Qt clients with loopback OGS peers and an independent GTP referee for live games."""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import time
from asyncio import StreamReader, StreamWriter
from asyncio.subprocess import Process
from collections.abc import AsyncGenerator, Awaitable, Callable, Coroutine, Mapping, Sequence
from contextlib import AbstractAsyncContextManager, AsyncExitStack, asynccontextmanager
from pathlib import Path
from typing import TYPE_CHECKING, Literal, NotRequired, Protocol, TypedDict, overload

if TYPE_CHECKING:
    from correspondence import Overview, OverviewRow
    from websockets.asyncio.server import ServerConnection

    OverviewResponse = asyncio.Future[Overview | None]


PLAYERS = (7, 9)
LETTERS = "ABCDEFGHJKLMNOPQRST"
BETA = "beta.online-go.com"
GAME = 10399


UiValue = (
    str
    | int
    | bool
    | None
    | Sequence[str]
    | Sequence[int]
    | Sequence[Sequence[str]]
    | Mapping[int, str | None]
    | Mapping[str, bool]
)
Payload = Mapping[str, object]
Frame = tuple[str, Payload, *tuple[int, ...]]  # Command, payload, optional ACK id.


class Launch(Protocol):
    def __call__(
        self, player: int, board_size: int, games: Sequence[OverviewRow] = ()
    ) -> AbstractAsyncContextManager[Client]: ...


class Score(TypedDict):
    territory: int
    stones: int
    komi: float
    total: float
    scoring_positions: str


class Player(TypedDict):
    id: int
    username: str


class BetaRecord(TypedDict):
    width: int
    height: int
    phase: str
    rules: str
    handicap: int
    initial_state: dict[str, str]
    players: dict[str, Player]
    komi: float
    outcome: str
    winner: int
    removed: str
    moves: list[list[int]]
    score: dict[str, Score]


class PlayerTime(TypedDict):
    thinking_time: float


class Clock(TypedDict):
    last_move: int
    current_player: int
    black_time: PlayerTime
    white_time: PlayerTime


class TimeControl(TypedDict):
    main_time: int


class LiveGame(TypedDict):
    width: int
    height: int
    rules: str
    komi: float
    moves: list[list[int]]
    allow_superko: NotRequired[bool]
    superko_algorithm: NotRequired[str]
    allow_self_capture: NotRequired[bool]
    allow_ko: NotRequired[bool]
    players: dict[str, Player]
    clock: Clock
    time_control: TimeControl


class LiveReport(TypedDict):
    moves: int
    captures: int
    result: str
    positions_checked: int
    undone_and_replayed: int
    cross_mode_switches_checked: bool
    source: NotRequired[str]


def check(ok: object, message: object) -> None:
    if not ok:
        raise RuntimeError(message)


def point(vertex: str, size: int = 19) -> int:
    vertex = vertex.upper()
    if vertex == "PASS":
        return -1
    check(
        len(vertex) >= 2
        and vertex[0] in LETTERS[:size]
        and vertex[1:].isascii()
        and vertex[1:].isdigit(),
        f"invalid GTP vertex: {vertex}",
    )
    return from_xy(LETTERS.index(vertex[0]), size - int(vertex[1:]), size)


def from_xy(x: int, y: int, size: int = 19) -> int:
    if x == y == -1:
        return -1
    check(0 <= x < size and 0 <= y < size, f"coordinate ({x}, {y}) outside {size}×{size} board")
    return y * size + x


def xy(index: int, size: int = 19) -> list[int]:
    if index == -1:
        return [-1, -1]
    check(0 <= index < size * size, f"intersection {index} outside {size}×{size} board")
    return [index % size, index // size]


def gtp_vertex(index: int, size: int = 19) -> str:
    x, y = xy(index, size)
    return "PASS" if index == -1 else f"{LETTERS[x]}{size - y}"


def encode(index: int, size: int = 19) -> str:
    return ".." if index == -1 else "".join(chr(97 + n) for n in xy(index, size))


def decode(move: str, size: int = 19) -> int:
    if move == "..":
        return -1
    check(
        len(move) == 2 and move.isascii() and move.islower() and move.isalpha(),
        f"invalid OGS coordinate: {move}",
    )
    x, y = (ord(c) - ord("a") for c in move)
    return from_xy(x, y, size)


async def beta_record() -> BetaRecord:
    from websockets.asyncio.client import connect

    # The only external connection is anonymous, read-only and closed before
    # the first UI action. Never forward client frames to beta or production.
    data = await asyncio.to_thread(
        subprocess.check_output,
        [
            "curl",
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "10",
            f"https://{BETA}/api/v1/games/{GAME}",
        ],
    )
    record: BetaRecord = json.loads(data)["gamedata"]
    async with asyncio.timeout(15), connect(f"wss://{BETA}/", close_timeout=2) as ws:
        await ws.send(json.dumps(["authenticate", {"jwt": "", "client": "Goban"}, 1]))
        await ws.send(json.dumps(["game/connect", {"game_id": GAME, "chat": False}, 2]))
        while True:
            frame: tuple[str, Payload] = tuple(json.loads(await ws.recv()))
            if frame[0] == f"game/{GAME}/gamedata":
                break
        rest: Payload = record
        for key in ("moves", "winner", "score", "outcome", "phase", "removed", "rules", "komi"):
            check(frame[1][key] == rest[key], f"beta REST/WebSocket mismatch: {key}")
    check(
        record["phase"] == "finished"
        and record["rules"] == "chinese"
        and record["width"] == record["height"] == 19
        and not record["handicap"]
        and record["initial_state"] == {"black": "", "white": ""}
        and record["komi"] == 7.5
        and record["outcome"] == "29.5 points"
        and record["winner"] == record["players"]["white"]["id"],
        "unexpected beta record",
    )
    print(
        f"OGS beta #{GAME}: guest REST and WebSocket agree; replaying {len(record['moves'])} moves locally"
    )
    return record


@asynccontextmanager
async def process(*args: str, **env: str) -> AsyncGenerator[Process, None]:
    child = await asyncio.create_subprocess_exec(
        *args,
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        env={**os.environ, **env},
    )
    try:
        yield child
    finally:
        assert child.stdin is not None
        child.stdin.close()
        try:
            await asyncio.wait_for(child.wait(), 6)
        except TimeoutError:
            child.kill()
            await child.wait()
            raise
    check(child.returncode == 0, f"{args[0]} exit {child.returncode}")


def connection_handler(
    tasks: asyncio.TaskGroup,
    handler: Callable[[StreamReader, StreamWriter], Coroutine[object, object, None]],
) -> Callable[[StreamReader, StreamWriter], None]:
    def connected(reader: StreamReader, writer: StreamWriter) -> None:
        tasks.create_task(handler(reader, writer))

    return connected


class Referee:
    def __init__(self, child: Process, size: int = 19) -> None:
        check(size in (9, 13, 19), f"unsupported board size: {size}")
        self.child = child
        self.size = size

    async def setup(self) -> None:
        await self.gtp(f"boardsize {self.size}")
        await self.gtp("clear_board")
        await self.gtp("komi 7.5")

    async def gtp(self, command: str) -> str:
        assert self.child.stdin is not None and self.child.stdout is not None
        self.child.stdin.write((command + "\n").encode())
        reply = (await self.child.stdout.readuntil(b"\n\n")).decode().strip()
        check(reply.startswith("="), f"GNU Go rejected {command}: {reply}")
        return reply[1:].strip()

    async def stones(self) -> str:
        cells = ["0"] * (self.size * self.size)
        for n, color in enumerate(("black", "white"), 1):
            for move in (await self.gtp(f"list_stones {color}")).split():
                cells[point(move, self.size)] = str(n)
        return "".join(cells)

    async def final_count(self, cells: str, dead: Sequence[str]) -> dict[str, Score]:
        # GNU Go settles open borders internally for final_score. Its GTP
        # territory lists contain only points empty on the original board.
        check(len(cells) == self.size * self.size, "wrong referee board length")
        removed = {point(v, self.size) for v in dead}
        rows: dict[str, Score] = {}
        for color, side, komi in [("1", "black", 0), ("2", "white", 7.5)]:
            vertices = await self.gtp(f"final_status_list {side}_territory")
            occupied = {i for i, stone in enumerate(cells) if stone == color}
            territory = {point(v, self.size) for v in vertices.split()} | (removed - occupied)
            living = occupied - removed
            area = living | territory
            rows[side] = Score(
                territory=len(territory),
                stones=len(living),
                komi=komi,
                total=len(area) + komi,
                scoring_positions="".join(encode(i, self.size) for i in sorted(area)),
            )
        return rows


class Client:
    # Bound by the loopback peer at authentication, and rebound on reconnect.
    ws: ServerConnection

    def __init__(self, child: Process, size: int = 19) -> None:
        check(size in (9, 13, 19), f"unsupported board size: {size}")
        self.child = child
        self.size = size
        self.commands: asyncio.Queue[Frame] = asyncio.Queue()

    async def ui(self, action: str, **fields: UiValue) -> None:
        assert self.child.stdin is not None and self.child.stdout is not None
        self.child.stdin.write(
            (json.dumps({"action": action, "size": self.size, **fields}) + "\n").encode()
        )
        if action != "quit":
            # Remote setup includes a cold engine handshake and the setup taps.
            reply = await asyncio.wait_for(
                self.child.stdout.readline(), 20 if action == "remote" else 9
            )
            check(reply == b"ok\n", f"Qt failed {action}: {reply!r}")

    async def emit(self, kind: str, data: object) -> None:
        await self.ws.send(json.dumps([f"game/42/{kind}", data]))

    async def expect(self, name: str, payload: Payload | None, ack: bool = True) -> Frame:
        frame = await asyncio.wait_for(self.commands.get(), 5)
        check(frame[:2] == (name, payload), f"expected {name} {payload}, got {frame}")
        if ack:
            await self.ws.send(json.dumps([frame[2], None]))
        return frame


async def search(client: Client, saved: int, size: int, reconnect: bool) -> None:
    choice = f"{size}×{size}"
    initial, cap, main = {9: (3, 30, 5), 13: (5, 30, 10), 19: (10, 60, 20)}[size]
    await client.ui("lobby", selected=saved)
    await client.ui(
        "find",
        choice=choice,
        terms=(
            f"{choice}    /    No handicap    /    ±3 ranks\n"
            "AGA preferred. Japanese rules also accepted.\n"
            f"Fischer preferred: {initial} min + 10 s per move ({cap} min cap)\n"
            f"Also accepted: {main} min + 5 × 30 s byo-yomi"
        ),
    )
    frame = await asyncio.wait_for(client.commands.get(), 5)
    check(frame[0] == "automatch/find_match", f"unexpected search: {frame}")
    entry = frame[1]
    check(
        entry["size_speed_options"]
        == [
            dict(size=f"{size}x{size}", speed="live", system=system)
            for system in ("fischer", "byoyomi")
        ],
        f"wrong live presets: {entry}",
    )
    check(
        entry["rules"] == dict(condition="preferred", value="aga")
        and entry["handicap"] == dict(condition="required", value="disabled")
        and entry["lower_rank_diff"] == entry["upper_rank_diff"] == 3,
        "wrong rated terms",
    )
    await client.ws.send(json.dumps(["automatch/entry", entry]))
    if reconnect:
        await client.ws.close()
        await client.expect("automatch/list", {}, ack=False)
        await client.ws.send(json.dumps(["automatch/entry", entry]))
    await client.ui("queue", choice=choice)
    cancel = {"uuid": entry["uuid"]}
    await client.expect("automatch/cancel", cancel)
    await client.ws.send(json.dumps(["automatch/cancel", cancel]))
    await client.ui("lobby", selected=size)


class DailyClient(Client):
    """Arm only the traffic caused by the next gesture or deliberate disconnect."""

    def __init__(self, child: Process) -> None:
        super().__init__(child)
        self.account: int | None = None
        self.login: int | None = None
        self.expected: list[str] = []
        self.fetch: tuple[asyncio.Event, OverviewResponse] | None = None
        self.subscription: int | None = None
        self.moves: list[tuple[int, str]] = []
        self.opens: list[int] = []
        self.gets = 0

    def connected(self, player: int) -> None:
        check(self.login == player, "unexpected sign-in, reconnect or account")
        self.account, self.login = player, None
        self.subscription = None

    def received(self, frame: Frame) -> None:
        name, data = frame[0], frame[1]
        if name == "game/latency":
            check(
                self.subscription and data["game_id"] == self.subscription,
                "latency for hidden game",
            )
            return
        check(
            self.expected and name == self.expected[0],
            f"unexpected {name}, expected {self.expected}",
        )
        self.expected.pop(0)
        if name == "game/connect":
            check(self.subscription in (None, data["game_id"]), "second board subscription")
            game_id = data["game_id"]
            assert isinstance(game_id, int)
            self.subscription = game_id
            self.opens.append(game_id)
        elif name in ("game/disconnect", "game/move", "game/removed_stones/accept"):
            check(data["game_id"] == self.subscription, "command for hidden board")
            if name == "game/disconnect":
                self.subscription = None
            elif name == "game/move":
                move = data["move"]
                assert self.subscription is not None and isinstance(move, str)
                self.moves.append((self.subscription, move))

    async def overview(self, player: int) -> Overview | None:
        if self.fetch is None or player != self.account:
            raise RuntimeError("unplanned overview or wrong account")
        started, response = self.fetch
        self.fetch = None
        self.gets += 1
        started.set()
        return await response

    @overload
    async def exchange(
        self,
        trigger: Awaitable[None],
        command: str | None = None,
        payload: Payload | None = None,
        *,
        login: int | None = None,
        fetch: Literal[True],
        ack: bool = True,
        then: tuple[str, Payload] | None = None,
    ) -> OverviewResponse: ...

    @overload
    async def exchange(
        self,
        trigger: Awaitable[None],
        command: str,
        payload: Payload | None = None,
        *,
        login: int | None = None,
        fetch: Literal[False] = False,
        ack: bool = True,
        then: tuple[str, Payload] | None = None,
    ) -> Frame: ...

    @overload
    async def exchange(
        self,
        trigger: Awaitable[None],
        command: None = None,
        payload: Payload | None = None,
        *,
        login: int | None = None,
        fetch: Literal[False] = False,
        ack: bool = True,
        then: tuple[str, Payload] | None = None,
    ) -> None: ...

    async def exchange(
        self,
        trigger: Awaitable[None],
        command: str | None = None,
        payload: Payload | None = None,
        *,
        login: int | None = None,
        fetch: bool = False,
        ack: bool = True,
        then: tuple[str, Payload] | None = None,
    ) -> OverviewResponse | Frame | None:
        self.expected = ([command] if command else []) + ([then[0]] if then else [])
        self.login = login
        pending = None
        if fetch:
            response: OverviewResponse = asyncio.get_running_loop().create_future()
            pending = self.fetch = asyncio.Event(), response
        await trigger
        frame = await self.expect(command, payload, ack=ack) if command else None
        if then:
            await self.expect(*then)
        if pending is not None:
            started, response = pending
            await asyncio.wait_for(started.wait(), 5)
            return response
        return frame

    def point(self, move: str) -> int:
        return decode(move, self.size)

    def position(self, moves: Sequence[str]) -> str:
        # These short synthetic histories contain no captures.
        cells = ["0"] * (self.size**2)
        for ply, move in enumerate(moves):
            if move != "..":
                index = self.point(move)
                check(cells[index] == "0", "overlapping fixture moves")
                cells[index] = str(1 + ply % 2)
        return "".join(cells)


async def resume_handicap(client: Client, fixture: LiveGame, preference: int) -> None:
    # Check rejection before loading a separate human game with free placement.
    size = client.size
    for game_id, width, height in [(41, 11, 11), (40, 9, 13), (43, size, size)]:
        # The listed size is supported. The first two connect replies contradict it.
        await client.ws.send(json.dumps(["active_game", dict(fixture, id=game_id, moves=[])]))
        await client.ui("resume", opponent="White")
        await client.expect("game/connect", {"game_id": game_id, "chat": False})
        game = dict(
            fixture,
            game_id=game_id,
            width=width,
            height=height,
            handicap=2,
            moves=[],
            free_handicap_placement=True,
            komi=0.5,
            clock=dict(
                fixture["clock"],
                game_id=game_id,
                current_player=7,
                last_move=time.time_ns() // 1_000_000,
            ),
        )
        await client.ws.send(json.dumps([f"game/{game_id}/gamedata", game]))
        if game_id != 43:
            await client.expect("game/disconnect", {"game_id": game_id}, ack=False)
            await client.ui("inspect", label="Find rated game")
            await client.ui("button", label="Back")
            await client.ui("lobby", selected=preference)
    cells = ["0"] * (size * size)
    last = -1
    for ply, index in enumerate((size * size - 1, 0)):
        await client.ui("board", ply=ply, mine=True, last=last, stones="".join(cells))
        await client.ui("move", point=index)
        await client.expect("game/move", {"game_id": 43, "move": encode(index, size)})
        await client.ws.send(
            json.dumps(["game/43/move", {"move_number": ply + 1, "move": xy(index, size)}])
        )
        cells[index] = "1"
        last = index
    await client.ui("board", ply=2, mine=False, last=last, stones="".join(cells), photo="handicap")
    await client.ws.send(
        json.dumps(
            [
                "game/43/removed_stones_accepted",
                {"phase": "finished", "winner": 7, "outcome": "Resignation"},
            ]
        )
    )
    await client.ui("finish", result="Black wins · Resignation")
    await client.expect("game/disconnect", {"game_id": 43}, ack=False)
    await client.ui("lobby", selected=preference)


async def cross_mode(
    client: Client,
    settings: Path,
    *,
    saved_offline: int = 19,
    saved_remote: int = 19,
    tap_play: bool = False,
) -> None:
    # A strict plain GTP peer makes the remote game end with territory, rather
    # than relying on an engine's play or score estimate to reach that state.
    commands = [
        ("name", "Loopback GTP"),
        ("list_commands", "genmove\nplay\nundo\nfinal_status_list"),
        ("boardsize 13", ""),
        ("clear_board", ""),
        ("komi 7.5", ""),
        ("play b N1", ""),
        ("genmove w", "pass"),
        ("play b pass", ""),
        ("final_status_list dead", ""),
    ]

    async def peer(reader: StreamReader, writer: StreamWriter) -> None:
        try:
            for expected, response in commands:
                line = (await reader.readline()).decode().strip()
                check(line == expected, f"expected remote {expected!r}, got {line!r}")
                writer.write(f"= {response}\n\n".encode())
                await writer.drain()
            check(not await reader.readline(), "unexpected remote command after scoring")
        finally:
            writer.close()
            await writer.wait_closed()

    async with asyncio.TaskGroup() as tasks:
        async with await asyncio.start_server(
            connection_handler(tasks, peer), "127.0.0.1", 0
        ) as server:
            port = server.sockets[0].getsockname()[1]
            # Seed the level and address without changing either saved size.
            settings.mkdir(exist_ok=True)
            (settings / "gnugo-level").write_text("0\n")
            (settings / "remote.json").write_text(json.dumps({"address": f"127.0.0.1:{port}"}))
            client.size = 9
            await client.ui(
                "offline-switch", saved=saved_offline, tapPlay=tap_play, photo="offline-9"
            )
            client.size = 13
            await client.ui(
                "remote",
                port=str(port),
                name="Loopback GTP",
                color=1,
                tap=["13×13"],
                remembered=["KataGo", "Black", "Normal", "Yes", f"{saved_remote}×{saved_remote}"],
                selected=["13×13"],
            )
            empty = "0" * 169
            await client.ui("board", ply=0, mine=True, stones=empty, photo="remote-13")
            hidden = ["Play", "Cancel"]
            if tap_play:
                await client.ui("gesture", point=0, phase="press", preview=0, absentLabels=hidden)
                await client.ui("gesture", point=-1, phase="release", absentLabels=hidden)
                await client.ui("board", ply=0, mine=True, stones=empty)
                await client.ui("gesture", point=0, phase="press", preview=0, absentLabels=hidden)
                await client.ui(
                    "gesture", point=168, phase="drag", preview=168, absentLabels=hidden
                )
                await client.ui("gesture", point=168, phase="release", absentLabels=hidden)
            else:
                await client.ui(
                    "gesture", point=168, preview=168, controls={"Play": True, "Cancel": True}
                )
                await client.ui("button", label="Play")
            cells = "0" * 168 + "1"
            await client.ui("board", ply=2, mine=True, last=-1, stones=cells)
            if tap_play:
                await client.ui("gesture", point=168, absentLabels=hidden)
                await client.ui("button", label="Pass")
                await client.ui("inspect", label="Confirm pass")
                await client.ui("gesture", point=0)
                await client.ui("button", label="Keep playing")
                await client.ui("board", ply=2, mine=True, last=-1, stones=cells)
            await client.ui("move", point=-1)
            score = dict(
                board=cells,
                stones="",
                black="".join(encode(i, 13) for i in range(168)),
                white="",
                blackTotal="169",
                whiteTotal="7.5",
            )
            await client.ui("accept", **score)
            await client.ui("finish", remote=True, result="Black wins · 161.5 points", **score)
            client.size = 9
            await client.ui("offline-switch", saved=9, tapPlay=tap_play, photo="offline-9-restored")
    client.size = 19


async def play(
    clients: Mapping[int, Client],
    engine: Referee,
    record: BetaRecord | None,
    directory: Path,
    settings: Path,
    saved: int,
    preference: int,
) -> LiveReport:
    size = engine.size

    async def both(*tasks: Awaitable[None]) -> None:
        await asyncio.gather(*tasks)

    async def broadcast(kind: str, data: object) -> None:
        await both(*(c.emit(kind, data) for c in clients.values()))

    fixture: LiveGame = json.loads(Path("tests/fixtures/game.json").read_text())
    history: list[list[int]] = []
    fixture.update(
        width=size,
        height=size,
        rules="chinese",
        komi=7.5,
        moves=history,
        allow_superko=False,
        superko_algorithm="csk",
        allow_self_capture=False,
        allow_ko=False,
    )
    for color in ("black", "white"):
        fixture["players"][color]["username"] = color.title()
    clock = fixture["clock"]
    main = {9: 300, 13: 600, 19: 1200}[size]
    fixture["time_control"]["main_time"] = main
    clock["black_time"]["thinking_time"] = main
    clock["white_time"]["thinking_time"] = main * 3 // 4
    clock["last_move"] = time.time_ns() // 1_000_000

    async def sync(client: Client) -> None:
        await client.expect("game/connect", {"game_id": 42, "chat": False})
        await client.emit("gamedata", fixture)

    positions = 0

    async def board(ply: int, last: int, stones: str, photo: str | None = None) -> None:
        nonlocal positions
        await both(
            *(
                c.ui(
                    "board",
                    ply=ply,
                    mine=player == PLAYERS[ply % 2],
                    last=last,
                    stones=stones,
                    **({"photo": photo} if photo else {}),
                )
                for player, c in clients.items()
            )
        )
        positions += len(clients)

    async def undo(player: int, response: str, count: int = 1) -> None:
        number = len(history)
        payload = {"game_id": 42, "move_number": number}
        requester = clients[player]
        opponent = clients[9 if player == 7 else 7]
        await requester.ui("button", label="Request undo")
        await requester.expect("game/undo/request", payload)
        await broadcast(
            "undo_requested",
            {"move_number": number, "requested_by": player, "undo_move_count": count},
        )
        await both(
            requester.ui("undo", mine=True, count=count),
            opponent.ui("undo", mine=False, count=count),
        )
        actor = requester if response == "Withdraw request" else opponent
        await actor.ui("button", label=response)
        if response == "Accept undo":
            await actor.expect("game/undo/accept", payload)
            await broadcast("undo_accepted", {"move_number": number, "undo_move_count": count})
        else:
            await actor.expect("game/undo/cancel", payload)
            await broadcast("undo_canceled", number)

    async def submit(color: str, vertex: str, drop: bool = False) -> str:
        ply = len(history)
        mover = clients[PLAYERS[ply % 2]]
        index = point(vertex, size)
        await mover.ui("move", point=index)
        await mover.expect("game/move", {"game_id": 42, "move": encode(index, size)}, ack=not drop)
        await engine.gtp(f"play {color} {vertex}")
        history.append(xy(index, size))
        now = time.time_ns() // 1_000_000
        player_time = clock["black_time"] if color == "black" else clock["white_time"]
        player_time["thinking_time"] -= (now - clock["last_move"]) / 1000
        clock.update(current_player=PLAYERS[1 - ply % 2], last_move=now)
        for client in clients.values():
            if drop and client is mover:
                await client.ws.close()
                await sync(client)
            else:
                await client.emit("move", {"move_number": ply + 1, "move": xy(index, size)})
                await client.emit("clock", clock)
        return await engine.stones()

    await engine.setup()
    switched = not record and size == 19
    if switched:
        await cross_mode(clients[7], settings / "7")
    for player, client in clients.items():
        await client.ui("button", label="Sign in with OGS")
        await client.expect("automatch/list", {}, ack=False)
        if not record:
            await search(client, saved, preference, reconnect=player == 9)
    if not record and not switched:
        await resume_handicap(clients[7], fixture, preference)
    for player, c in clients.items():
        other = "white" if player == 7 else "black"
        players = dict(fixture["players"])
        players[other] = {**players[other], "username": "Other live opponent"}
        await c.ws.send(json.dumps(["active_game", dict(fixture, id=41, players=players)]))
        await c.ws.send(json.dumps(["active_game", dict(fixture, id=42)]))
        await c.ui("resume", opponent=other.title())
    await both(*(sync(c) for c in clients.values()))
    last, passes, captures = -1, 0, 0
    stones = "0" * (size * size)
    undone = None
    with (directory / "moves.jsonl").open("w") as log:
        for ply in range(600):
            who = PLAYERS[ply % 2]
            photo = {0: "opening", 5: "recovered", 30: "play"}.get(ply)
            await board(ply, last, stones, photo)
            if not ply and switched:
                for file, saved_size in [
                    ("gnugo-size", 9),
                    ("remote-size", 13),
                    ("quick-match-size", preference),
                ]:
                    check(
                        (settings / "7" / file).read_text().strip() == str(saved_size),
                        f"{file} changed across modes",
                    )
                print(
                    "PASS same-process offline 9×9 → remote GTP 13×13 → offline 9×9 → OGS resume 19×19"
                )
            if ply == 2:
                await undo(9, "Withdraw request")
                await board(ply, last, stones)
            if ply == 3:
                # White's request after Black replied would remove both moves.
                await undo(9, "Decline undo", count=2)
                await board(ply, last, stones)
            color = "black" if who == 7 else "white"
            if record:
                x, y = record["moves"][ply][:2]
                vertex = gtp_vertex(from_xy(x, y, size), size)
            else:
                vertex = await engine.gtp(f"reg_genmove {color}")
            index = point(vertex, size)
            # Lose the fifth move's acknowledgement AND broadcast on the moving
            # socket. The resumed board must come from history, not a retry.
            after = await submit(color, vertex, drop=ply == 4)
            taken = after.count("0") - stones.count("0") + int(index >= 0)
            # The public replay need not contain a capture. Self-play must
            # actually put captured stones back, not just erase the last stone.
            if undone is None and (ply == 7 if record else taken > 0):
                await board(ply + 1, index, after, "before-undo")
                await undo(who, "Accept undo")
                await engine.gtp("undo")
                history.pop()
                check(await engine.stones() == stones, "GTP undo did not restore the position")
                clock.update(current_player=who, last_move=time.time_ns() // 1_000_000)
                await both(*(sync(c) for c in clients.values()))
                await board(ply, last, stones, "restored")
                check(await submit(color, vertex) == after, "replayed move changed the position")
                undone = ply + 1
            captures += taken
            stones, last = after, index
            log.write(
                json.dumps({"ply": ply + 1, "color": color, "move": vertex, "captures": captures})
                + "\n"
            )
            log.flush()
            passes = passes + 1 if index == -1 else 0
            if passes == 2:
                break
        check(passes == 2, "no natural double pass in 600 moves")
        if undone is None:
            raise RuntimeError("no accepted undo")
    if record:
        check(len(history) == len(record["moves"]), "early end of beta recording")
        outcome, removed, winner = record["outcome"], record["removed"], 9
        rows = record["score"]
    else:
        check(captures > 0, "self-play never captured a stone")
        score = await engine.gtp("final_score")
        winner = {"B": 7, "W": 9}[score[0]]
        outcome = f"{float(score[2:]):g} points"
        dead = (await engine.gtp("final_status_list dead")).split()
        removed = "".join(sorted(encode(point(v, size), size) for v in dead))
        rows = await engine.final_count(stones, dead)
        margin = rows["black"]["total"] - rows["white"]["total"]
        check(
            margin == float(score[2:]) * (1 if winner == 7 else -1),
            "GNU Go territory does not account for the final margin",
        )
    await broadcast("phase", "stone removal")
    await broadcast("removed_stones", {"all_removed": removed})
    for player, client in clients.items():
        await client.ui("accept", stones=removed, board=stones, both=not record)
        await client.expect(
            "game/removed_stones/accept",
            {"game_id": 42, "stones": removed, "strict_seki_mode": False},
        )
        await broadcast("removed_stones_accepted", {"player_id": player, "stones": removed})
    expected: dict[str, str] = {}
    final = {"phase": "finished", "winner": winner, "outcome": outcome, "score": rows}
    result = ("Black" if winner == 7 else "White") + " wins · " + outcome
    for side, row in rows.items():
        # A score of zero territory permits no squares on empty intersections.
        expected[side] = row["scoring_positions"] if row["territory"] else ""
        expected[side + "Total"] = f"{row['total']:g}"
    await broadcast("removed_stones_accepted", final)
    for c in clients.values():
        await c.ui(
            "finish", result=result, board=stones, stones=removed, both=not record, **expected
        )
        await c.expect("game/disconnect", {"game_id": 42}, ack=False)
        await c.ui("lobby", selected=preference)
    if switched:
        await resume_handicap(clients[7], fixture, preference)
    for player, c in clients.items():
        await c.ui("home", remote=player == 9)
        await c.ui("button", label="Sign in with OGS")
        await c.expect("automatch/list", {}, ack=False)
        await c.ui("lobby", selected=preference)
        await c.ui("home", remote=player == 9)
        await c.ui("quit")
    await engine.gtp("quit")
    return LiveReport(
        moves=len(history),
        captures=captures,
        result=result,
        positions_checked=positions,
        undone_and_replayed=undone,
        cross_mode_switches_checked=switched,
    )


async def scenario(
    directory: Path,
    size: int | None,
    record: BetaRecord | None,
    settings: Path,
    saved: int | None = None,
    preference: int | None = None,
    *,
    tap_play: bool = False,
    result_save: bool = False,
    library_lifecycle: bool = False,
) -> Mapping[str, object]:
    from correspondence import NOW, enable_auto_advance, exercise, exercise_auto_advance
    from websockets.asyncio.server import serve

    daily = size is None and not tap_play
    active_games: Overview = []
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "7-failure.png").unlink(missing_ok=True)
    clients: dict[int, Client] = {}
    closed: list[int] = []
    failures: list[Exception] = []

    def daily_client() -> DailyClient:
        client = clients[7]
        assert isinstance(client, DailyClient)
        return client

    async def peer(ws: ServerConnection) -> None:
        # websockets logs handler exceptions without failing serve(). Retain
        # the error even if a subsequent reconnect would otherwise succeed.
        try:
            await socket(ws)
        except Exception as error:
            failures.append(error)
            raise

    async def socket(ws: ServerConnection) -> None:
        assert ws.request is not None
        player = int(ws.request.path[1:])
        client = daily_client() if daily else clients[player]
        if isinstance(client, DailyClient):
            client.connected(player)
        client.ws = ws
        auth: Frame = tuple(json.loads(await ws.recv()))
        check(
            auth[0] == "authenticate" and auth[1]["jwt"] == "loopback", "unexpected authentication"
        )
        user: dict[str, str | int] = {"id": player, "username": "Black" if player == 7 else "White"}
        if daily and player == 7:
            user["ranking"] = 13
        await ws.send(json.dumps([auth[2], user]))
        async for message in ws:
            frame: Frame = tuple(json.loads(message))
            if frame[0] == "net/ping":
                await ws.send(
                    json.dumps(
                        [
                            "net/pong",
                            {
                                "client": frame[1]["client"],
                                "server": NOW if daily else time.time_ns() // 1_000_000,
                            },
                        ]
                    )
                )
            else:
                if isinstance(client, DailyClient):
                    client.received(frame)
                if frame[0] != "game/latency":
                    client.commands.put_nowait(frame)
        if library_lifecycle:
            check(client.commands.empty(), "save or review sent an unexpected OGS command")
        closed.append(player)

    async def overview(reader: StreamReader, writer: StreamWriter) -> None:
        try:
            request = await reader.readuntil(b"\r\n\r\n")
            check(request.startswith(b"GET /api/v1/ui/overview "), "unexpected loopback URL")
            headers: dict[bytes, bytes] = {}
            for line in request.lower().splitlines()[1:]:
                if line:
                    key, value = line.split(b": ", 1)
                    headers[key] = value
            check(not {b"authorization", b"cookie"} & headers.keys(), "credentials on loopback")
            player = int(headers[b"x-goban-test-player"])
            games = await daily_client().overview(player) if daily else active_games
            status = "503 Unavailable" if games is None else "200 OK"
            body = json.dumps({"active_games": games}).encode()
            writer.write(
                f"HTTP/1.1 {status}\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
                + body
            )
            await writer.drain()
        finally:
            writer.close()
            await writer.wait_closed()

    lifecycle_games = None
    async with asyncio.timeout(120), asyncio.TaskGroup() as tasks, AsyncExitStack() as stack:
        server = await stack.enter_async_context(serve(peer, "127.0.0.1", 0, close_timeout=1))
        http = await stack.enter_async_context(
            await asyncio.start_server(connection_handler(tasks, overview), "127.0.0.1", 0)
        )

        @asynccontextmanager
        async def launch(
            player: int, board_size: int | None, games: Sequence[OverviewRow] = ()
        ) -> AsyncGenerator[Client, None]:
            active_games[:] = games
            async with process(
                ".work/host/goban-host",
                "acceptance",
                ".work/acceptance",
                GOBAN_TEST_DIR=str(directory),
                GOBAN_TEST_PLAYER=str(player),
                GOBAN_TEST_SCENARIO="correspondence" if daily else "live",
                GOBAN_TEST_NOW=str(NOW) if daily else "",
                GOBAN_OFFLINE_DIR=str(settings / str(player)),
                GOBAN_TEST_OVERVIEW_PORT=str(http.sockets[0].getsockname()[1]),
                GOBAN_TEST_PORT=str(next(iter(server.sockets)).getsockname()[1]),
            ) as device:
                client = DailyClient(device) if board_size is None else Client(device, board_size)
                clients[player] = client
                yield client

        result: Mapping[str, object]
        if library_lifecycle:
            from library_lifecycle import exercise_sources

            lifecycle_games = await exercise_sources(launch, settings / "7", directory)
            result = {game.name: game.size for game in lifecycle_games}
        elif result_save:
            from result_save import exercise_result_save

            await exercise_result_save(launch, settings / "7")
            result = {"sources": ["GNU Go", "remote GTP", "OGS live", "OGS correspondence"]}
        elif tap_play:
            from tap_to_play import exercise_tap_to_play

            result = await exercise_tap_to_play(launch, settings / "7")
        elif daily:
            async with launch(7, size):
                client = daily_client()
                daily_result = await exercise(client)
                check(
                    client.commands.empty() and client.subscription is None,
                    "extra command or open game",
                )
            async with launch(7, size):
                await enable_auto_advance(daily_client(), settings / "7")
            async with launch(7, size):
                client = daily_client()
                daily_result["auto_advance"] = await exercise_auto_advance(client)
                check(
                    client.commands.empty() and client.subscription is None,
                    "extra command or open game",
                )
            result = daily_result
        else:
            assert size is not None and saved is not None and preference is not None
            for player in PLAYERS:
                await stack.enter_async_context(launch(player, size))
            engine = Referee(
                await stack.enter_async_context(
                    process(
                        "gnugo",
                        "--mode",
                        "gtp",
                        "--level",
                        "0",
                        "--never-resign",
                        "--chinese-rules",
                        "-r",
                        "23",
                    )
                ),
                size,
            )
            live_result = await play(
                clients, engine, record, directory, settings, saved, preference
            )
            live_result["source"] = f"beta #{GAME} replay" if record else "GNU Go self-play"
            result = live_result
    if failures:
        raise failures[0]
    if lifecycle_games is not None:
        from library_lifecycle import verify_relaunch

        check(closed == [7, 7], f"unexpected library lifecycle socket closures: {closed}")
        async with asyncio.timeout(60):
            await verify_relaunch(settings / "7", directory, lifecycle_games)
        return result
    if result_save:
        check(closed == [7, 7], f"unexpected result-save socket closures: {closed}")
        return result
    if tap_play:
        print(f"PASS Tap to play {result} — {directory}")
        return result
    if daily:
        check(closed == [7, 7, 7, 7, 9, 7, 7, 7], f"unexpected socket closures: {closed}")
        print(f"PASS correspondence {result} — {directory}")
        return result
    expected = [7, 7, 7, 9, 9] if record else [7, 7, 7, 9, 9, 9]
    check(sorted(closed) == expected, f"incomplete WebSocket handshakes: {closed}")
    for c in clients.values():
        check(c.commands.empty(), "unexpected additional client command")
    print(f"PASS {size}×{size} {result} — {directory}")
    return result


async def main(mode: str) -> None:
    check(
        mode
        in (
            "acceptance",
            "acceptance-correspondence",
            "acceptance-tap-to-play",
            "acceptance-beta",
            "acceptance-result-save",
            "acceptance-library-lifecycle",
        ),
        "unknown test mode",
    )
    directory = Path("dist") / mode
    report = directory / "result.json"
    report.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(dir=".work/host") as temp:
        settings = Path(temp).resolve()
        result: Mapping[str, object] | dict[int | str, Mapping[str, object]]
        if mode == "acceptance-beta":
            result = await scenario(directory, 19, await beta_record(), settings, 19, 19)
        elif mode == "acceptance-correspondence":
            result = await scenario(directory, None, None, settings)
        elif mode == "acceptance-tap-to-play":
            result = await scenario(directory, 19, None, settings, tap_play=True)
        elif mode == "acceptance-result-save":
            result = await scenario(directory, 9, None, settings, result_save=True)
        elif mode == "acceptance-library-lifecycle":
            result = await scenario(directory, 9, None, settings, library_lifecycle=True)
        else:
            combined: dict[str | int, Mapping[str, object]] = {
                "correspondence": await scenario(
                    directory / "correspondence", None, None, settings
                ),
                "tap_to_play": await scenario(
                    directory / "tap-to-play", 19, None, settings / "tap-to-play", tap_play=True
                ),
            }
            saved = 19
            for size, preference in [(9, 13), (13, 19), (19, 9)]:
                combined[size] = await scenario(
                    directory / str(size), size, None, settings, saved, preference
                )
                saved = preference
            result = combined
    report.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1]))
