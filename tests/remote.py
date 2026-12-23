"""A real device host vs. the loopback KataGo launcher, with GNU Go playing by touch."""

import asyncio
import json
import os
import signal
import socket
import sys
from asyncio import StreamReader, StreamWriter
from collections.abc import AsyncGenerator, Iterable
from contextlib import asynccontextmanager, suppress
from pathlib import Path
from typing import NotRequired, TextIO, TypedDict

from acceptance import Client, Referee, UiValue, check, connection_handler, encode, point, process

LOOPBACK = "127.0.0.1"


Profile = tuple[str | None, float, float, str]
Case = tuple[int, str, str, list[str], list[str], str | None, Profile]


class Model(TypedDict):
    usesHumanSLProfile: bool


class Rules(TypedDict):
    ko: str
    scoring: str
    whiteHandicapBonus: str
    suicide: bool


class GameResult(TypedDict):
    moves: int
    captures: int
    positions_checked: int
    result: str


class Opening(TypedDict):
    size: int
    opponent: str
    move: str


class Report(TypedDict):
    games: dict[int, GameResult]
    human_openings: list[Opening]
    refusal_preserved_settings: NotRequired[bool]


@asynccontextmanager
async def launcher() -> AsyncGenerator[int, None]:
    with socket.socket() as sock:
        sock.bind((LOOPBACK, 0))
        port: int = sock.getsockname()[1]
    env = dict(os.environ, KATAGO_HOST=LOOPBACK, KATAGO_PORT=str(port), KATAGO_ACCEPTANCE="1")
    server = await asyncio.create_subprocess_exec(
        sys.executable,
        "scripts/katago.py",
        env=env,
        start_new_session=True,
        stdout=asyncio.subprocess.PIPE,
    )
    try:
        assert server.stdout is not None
        while line := await asyncio.wait_for(server.stdout.readline(), 60):
            if line.startswith(b"KataGo ready"):
                yield port
                return
        raise RuntimeError("KataGo launcher exited before readiness")
    finally:
        # Ctrl-C lets the launcher terminate and reap its current engine.
        if server.returncode is None:
            server.send_signal(signal.SIGINT)
        try:
            await asyncio.wait_for(server.wait(), 5)
        except TimeoutError:
            with suppress(ProcessLookupError):
                os.killpg(server.pid, signal.SIGKILL)
            await server.wait()
            raise


class Wire:
    """Forward unmodified GTP. Hold replies until the pending frame has been checked."""

    size: int
    expected: Profile

    def __init__(self, port: int) -> None:
        self.port = port
        self.replies: asyncio.Queue[tuple[str, str, asyncio.Future[bool]]] = asyncio.Queue()
        self.plays: list[int] = []
        self.refuse_size = False

    async def settings(
        self, engine: StreamReader, writer: StreamWriter, initial: bool = False
    ) -> None:
        async def query(command: str) -> str:
            writer.write((command + "\n").encode())
            response = await engine.readuntil(b"\n\n")
            check(response.startswith(b"="), f"{command}: {response!r}")
            return response[1:].decode().strip()

        rules: Rules = json.loads(await query("kata-get-rules"))
        check(
            rules["ko"] == "SITUATIONAL"
            and rules["scoring"] == "AREA"
            and rules["whiteHandicapBonus"] == "N-1"
            and not rules["suicide"],
            f"not AGA: {rules}",
        )
        check(float(await query("kata-get-param maxTime")) == 5, "wrong search time")
        check(await query("kata-get-param ponderingEnabled") == "true", "not pondering")
        if initial:
            models: list[Model] = json.loads(await query("kata-get-models"))
            check(len(models) == 2 and models[1]["usesHumanSLProfile"], "missing HumanSL model")
            return
        profile, early, late, resign = self.expected
        check(float(await query("get_komi")) == 7.5, "wrong komi")
        check(
            float(await query("kata-get-param humanSLChosenMoveProp")) == int(bool(profile)),
            "wrong human move selection",
        )
        if profile:
            check(await query("kata-get-param humanSLProfile") == profile, f"expected {profile}")
        check(
            float(await query("kata-get-param chosenMoveTemperatureEarly")) == early
            and float(await query("kata-get-param chosenMoveTemperature")) == late,
            "wrong variety",
        )
        check(await query("kata-get-param allowResignation") == resign, "wrong engine resignation")

    async def relay(self, reader: StreamReader, client: StreamWriter) -> None:
        engine, writer = await asyncio.open_connection(LOOPBACK, self.port)
        self.plays = []
        size = None
        try:
            while line := await reader.readline():
                command = line.decode().strip().lower()
                if command.startswith("boardsize "):
                    size = int(command.split()[1])
                    check(size == self.size, f"sent boardsize {size}, expected {self.size}")
                    if self.refuse_size:
                        client.write(b"? unsupported board size\n\n")
                        await client.drain()
                        check(
                            not await reader.readline(),
                            "sent another command after boardsize refusal",
                        )
                        return
                writer.write(line)
                response = await engine.readuntil(b"\n\n")
                check(response.startswith(b"="), f"KataGo rejected {command}: {response!r}")
                if command == "name":
                    await self.settings(engine, writer, initial=True)
                if command.startswith("komi "):
                    check(size == self.size, "missing boardsize before komi")
                    await self.settings(engine, writer)
                if command.startswith("play "):
                    assert size is not None
                    self.plays.append(point(command.split()[2], size))
                if command.startswith(("genmove ", "final_status_list ")):
                    forward: asyncio.Future[bool] = asyncio.get_running_loop().create_future()
                    self.replies.put_nowait((command, response[1:].decode().strip(), forward))
                    if not await forward:
                        return
                client.write(response)
        finally:
            writer.close()
            client.close()

    async def receive(self, expected: str, drop: bool = False) -> str:
        command, reply, forward = await asyncio.wait_for(self.replies.get(), 20)
        if expected == "opening":
            expected = "genmove w" if self.plays else "genmove b"
        check(command == expected, f"expected {expected}, got {command}")
        forward.set_result(not drop)
        return reply


def count(cells: str, dead: str, size: int) -> dict[str, str]:
    # Count AGA area independently from the rendered score, using KataGo's
    # dead stones (GNU Go's own final_score can settle open borders differently).
    removed = [point(v, size) for v in dead.split()]
    alive = list(cells)
    for i in removed:
        check(alive[i] != "0", "KataGo marked an empty point dead")
        alive[i] = "0"
    area = {c: {i for i, stone in enumerate(alive) if stone == c} for c in "12"}
    empty = set(range(size * size)) - area["1"] - area["2"]
    while empty:
        region = [empty.pop()]
        borders: set[str] = set()
        for i in region:
            for j in (i - size, i + size, i - 1, i + 1):
                if not 0 <= j < size * size or abs(i % size - j % size) > 1:
                    continue
                if j in empty:
                    region.append(j)
                    empty.remove(j)
                elif alive[j] != "0":
                    borders.add(alive[j])
        if len(borders) == 1:
            area[borders.pop()].update(region)
    black, white = len(area["1"]), len(area["2"]) + 7.5
    winner = "Black" if black > white else "White"

    def coordinates(indices: Iterable[int]) -> str:
        return "".join(encode(i, size) for i in indices)

    return dict(
        board=cells,
        stones=coordinates(removed),
        black=coordinates(area["1"]),
        white=coordinates(area["2"]),
        blackTotal=str(black),
        whiteTotal=str(white),
        result=f"{winner} wins · {abs(black - white):g} points",
    )


async def play(client: Client, wire: Wire, engine: Referee, log: TextIO) -> GameResult:
    ui = client.ui
    size = engine.size
    history: list[int] = []
    cells = "0" * (size * size)
    captures = positions = 0

    async def board(photo: str | None = None, pending: bool = False) -> None:
        nonlocal positions
        await ui(
            "board",
            ply=len(history),
            mine=not pending,
            pending=pending,
            last=history[-1] if history else -1,
            stones=cells,
            **({"photo": photo} if photo else {}),
        )
        positions += 1

    async def record(color: str, vertex: str) -> int:
        nonlocal cells, captures
        index = point(vertex, size)
        await engine.gtp(f"play {color} {vertex}")
        after = await engine.stones()
        taken = after.count("0") - cells.count("0") + int(index >= 0)
        captures += taken
        history.append(index)
        cells = after
        log.write(
            json.dumps(dict(ply=len(history), color=color, move=vertex, captures=captures)) + "\n"
        )
        return taken

    await board("opening")
    undone = False
    while len(history) < 600:
        move = await engine.gtp("reg_genmove black")
        await ui("move", point=point(move, size))
        taken = await record("black", move)
        await board("capture" if taken and taken == captures else None, pending=True)
        if history[-2:] == [-1, -1]:
            break
        if len(history) in (5, 9):
            # First recover automatically, then lose the retry too. The manual
            # reconnect must preserve the same pending stone and locked board.
            await wire.receive("genmove w", drop=True)
            if len(history) == 9:
                await wire.receive("genmove w", drop=True)
                check(wire.plays == history, "incorrect automatic retry")
                await ui(
                    "reconnect",
                    ply=len(history),
                    mine=False,
                    disconnected=True,
                    last=history[-1],
                    stones=cells,
                    photo="disconnected",
                )
                positions += 1
        reply = await wire.receive("genmove w")
        if len(history) in (5, 9):
            check(wire.plays == history, f"incorrect replay: {wire.plays} vs {history}")
        taken = await record("white", reply)
        if history[-2:] == [-1, -1]:
            break
        photo = {2: "reply", 6: "recovered", 60: "play"}.get(len(history))
        await board("capture" if taken and taken == captures else photo)
        if not undone:
            check(cells.count("1") == cells.count("2") == 1, "missing opening pair")
            await ui("button", label="Undo")
            for _ in range(2):
                await engine.gtp("undo")
            history.clear()
            cells = await engine.stones()
            check(cells == "0" * (size * size), "GNU Go undo failed")
            await board("restored")
            log.write('{"undo":2}\n')
            undone = True
    check(history[-2:] == [-1, -1] and captures and undone, "missing double pass, capture or undo")
    score = count(cells, await wire.receive("final_status_list dead"), size)
    await ui("accept", **score)
    await ui("finish", remote=True, **score)
    return GameResult(
        moves=len(history), captures=captures, positions_checked=positions, result=score["result"]
    )


async def main(host: str, app: str) -> None:
    directory = Path(os.environ["GOBAN_TEST_DIR"])
    report = directory / "result.json"
    report.unlink(missing_ok=True)
    async with asyncio.timeout(300), launcher() as port, asyncio.TaskGroup() as tasks:
        wire = Wire(port)
        server = await asyncio.start_server(connection_handler(tasks, wire.relay), LOOPBACK, 0)
        address = str(server.sockets[0].getsockname()[1])
        async with (
            server,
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
            ) as child,
        ):
            check(await Referee(child).gtp("version") == "3.8", "GNU Go 3.8 required")
            base = ["KataGo", "Black", "Normal", "No"]
            modern = ["Modern human", "White", "Low", "Yes"]
            classical = ["Classical human", "Black", "High", "Yes"]
            historical = ["Historical pro", "Random", "Normal", "No"]
            recent = ["Historical pro", "White", "Normal", "No"]
            ordinary = (None, 0.5, 0.1, "false")
            rank_20k = ("rank_20k", 0.5, 0.3, "true")
            preaz_9d = ("preaz_9d", 1.2, 1.0, "true")
            pro_1800 = ("proyear_1800", 0.85, 0.7, "false")
            pro_2023 = ("proyear_2023", 0.85, 0.7, "false")
            cases: list[Case] = [
                (9, "game", "KataGo", ["No"], base, None, ordinary),
                (13, "game", "KataGo", [], base, None, ordinary),
                (19, "game", "KataGo", [], base, None, ordinary),
                (
                    9,
                    "modern",
                    "KataGo · Modern 20k",
                    ["Modern human"] + ["−"] * 15 + ["White", "Low", "Yes"],
                    modern,
                    "20k",
                    rank_20k,
                ),
                (13, "modern", "KataGo · Modern 20k", [], modern, "20k", rank_20k),
                (19, "modern", "KataGo · Modern 20k", [], modern, "20k", rank_20k),
                (
                    9,
                    "classical",
                    "KataGo · Classical 9d",
                    ["Classical human"] + ["+"] * 28 + ["Black", "High"],
                    classical,
                    "9d",
                    preaz_9d,
                ),
                (13, "classical", "KataGo · Classical 9d", [], classical, "9d", preaz_9d),
                (19, "classical", "KataGo · Classical 9d", [], classical, "9d", preaz_9d),
                (
                    9,
                    "historical",
                    "KataGo · Pro 1800",
                    ["Historical pro"] + ["−10"] * 17 + ["Random", "Normal", "No"],
                    historical,
                    "1800",
                    pro_1800,
                ),
                (19, "historical", "KataGo · Pro 1800", [], historical, "1800", pro_1800),
                (
                    19,
                    "recent",
                    "KataGo · Pro 2023",
                    ["+10"] * 23 + ["−", "+", "White"],
                    recent,
                    "2023",
                    pro_2023,
                ),
                (13, "historical", "KataGo · Pro 2023", [], recent, "2023", pro_2023),
                (9, "refused", "", [], recent, "2023", pro_2023),
                (13, "restored", "KataGo · Pro 2023", [], recent, "2023", pro_2023),
            ]
            previous: dict[str, UiValue] = {}
            result = Report(games={}, human_openings=[])
            for size, label, name, taps, selected, value, wire.expected in cases:
                wire.size = size
                wire.refuse_size = label == "refused"
                size_label = f"{size}×{size}"
                selected = [*selected, size_label]
                case = f"{size}-{label}"
                engine = Referee(child, size)
                await engine.setup()
                async with process(
                    host, "remote-acceptance", app, GOBAN_TEST_PLAYER=case
                ) as device:
                    client = Client(device, size)
                    ui = client.ui
                    color = {"Random": 0, "Black": 1, "White": 2}[selected[1]]
                    await ui(
                        "remote",
                        port=address,
                        name=name,
                        color=color,
                        tap=[size_label, *taps],
                        selected=selected,
                        openingOnly=label != "game",
                        refusal=wire.refuse_size,
                        **previous,
                        **({"value": value} if value else {}),
                    )
                    if wire.refuse_size:
                        await ui("quit")
                        continue
                    previous = dict(remembered=selected, rememberedValue=value)
                    if label == "game":
                        with (directory / f"{size}-moves.jsonl").open("w", buffering=1) as log:
                            result["games"][size] = await play(client, wire, engine, log)
                    else:
                        move = await wire.receive("opening")
                        index = point(move, size)
                        check(index != -1, "missing KataGo opening")
                        black = bool(wire.plays)
                        if black:
                            check(wire.plays == [point("D4", size)], "wrong Black opening")
                            await engine.gtp("play black D4")
                        winner = "White" if black else "Black"
                        await engine.gtp(f"play {winner} {move}")
                        await ui(
                            "board",
                            ply=2 if black else 1,
                            mine=True,
                            last=index,
                            stones=await engine.stones(),
                            photo="opening",
                        )
                        await ui("resign")
                        await ui("finish", remote=True, result=f"{winner} wins · Resignation")
                        result["human_openings"].append(
                            Opening(size=size, opponent=name, move=move)
                        )
                    await ui("quit")
            result["refusal_preserved_settings"] = True
            await Referee(child).gtp("quit")
    report.write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS GNU Go vs remote KataGo {result} — {directory}")


if __name__ == "__main__":
    asyncio.run(main(*sys.argv[1:]))
