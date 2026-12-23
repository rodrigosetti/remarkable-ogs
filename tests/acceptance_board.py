"""Exercise shared acceptance commands against a real Board and independent GNU Go."""

import asyncio
import json
import os
import sys
from asyncio.subprocess import Process
from collections.abc import Mapping, Sequence
from pathlib import Path

from acceptance import (
    Client,
    Referee,
    check,
    decode,
    encode,
    from_xy,
    gtp_vertex,
    point,
    process,
    xy,
)


async def rejected(
    args: Sequence[str], env: Mapping[str, str], size: int, cells: str, message: str
) -> None:
    child = await asyncio.create_subprocess_exec(
        *args,
        env={**os.environ, **env},
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    command = dict(action="board", size=size, ply=0, mine=True, stones=cells, last=-1)
    out, err = await asyncio.wait_for(child.communicate((json.dumps(command) + "\n").encode()), 9)
    check(child.returncode == 1 and not out and message.encode() in err, (out, err))


async def exercise(host: str, child: Process, size: int) -> None:
    args = (host, "board-acceptance", str(Path("tests/fixtures/AcceptanceBoard.qml").resolve()))
    env = dict(GOBAN_TEST_SIZE=str(size), GOBAN_TEST_PLAYER=str(size))
    end, center = size - 1, size // 2
    corners = [0, end, end * size, size * size - 1]
    right = {9: "J", 13: "N", 19: "T"}[size]
    check(
        [gtp_vertex(i, size) for i in corners] == [f"A{size}", f"{right}{size}", "A1", f"{right}1"],
        "GTP orientation or column lettering",
    )
    check(encode(corners[-1], size) == chr(97 + end) * 2, "OGS bottom-right coordinate")
    for i in range(-1, size * size):
        x, y = xy(i, size)
        check(
            point(gtp_vertex(i, size), size)
            == decode(encode(i, size), size)
            == from_xy(x, y, size)
            == i,
            f"coordinate round trip at {size}×{size} point {i}",
        )

    engine = Referee(child, size)
    await engine.setup()
    empty = await engine.stones()
    check(empty == "0" * (size * size), "wrong empty referee board")
    async with process(*args, **env) as device:
        ui = Client(device, size).ui
        await ui("board", ply=0, mine=True, last=-1, stones=empty)
        cells = empty
        for ply, i in enumerate([*corners, center * (size + 1)], 1):
            await ui("move", point=i)
            color = "black" if ply % 2 else "white"
            await engine.gtp(f"play {color} {gtp_vertex(i, size)}")
            cells = await engine.stones()
            await ui("board", ply=ply, mine=True, last=i, stones=cells)
        await ui("button", label="Score")
        await ui(
            "accept",
            board=cells,
            stones=encode(0, size) + encode(end, size),
            both=True,
            black=encode(end * size + 1, size),
            white=encode(end - 1, size),
        )
        await ui("quit")

    # Same-sized but different position, one omitted intersection, one extra,
    # and an expected size that disagrees with the rendered board.
    await rejected(args, env, size, empty[:-1] + "1", "board pixels or last-move marker disagree")
    for bad in (empty[:-1], empty + "0"):
        await rejected(args, env, size, bad, "board or screenshot dimensions")
    other = 13 if size == 9 else 9
    await rejected(args, env, other, "0" * (other * other), "unexpected rendered board size")
    print(
        f"PASS {size}×{size}: {size * size} intersections, corners, center, markers and mismatch rejection"
    )


async def main(host: str) -> None:
    async with asyncio.timeout(60), process("gnugo", "--mode", "gtp", "--chinese-rules") as engine:
        for size in (9, 13, 19):
            await exercise(host, engine, size)
        await Referee(engine).gtp("quit")


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1]))
