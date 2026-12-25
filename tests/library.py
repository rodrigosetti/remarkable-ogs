"""Play back private, synthetic games through the packaged UI, then start GNU Go."""

import asyncio
import os
import sys
from pathlib import Path

from acceptance import Client, decode, gtp_vertex, process

MOVES = "ba aa ab pass gc cg gg cd dc df fd ed cf".split()


def seed(directory: Path) -> Path:
    directory.mkdir()
    for day in range(1, 13):
        size = (19, 13, 9)[(day - 1) % 3]
        body = ";B[ss]" if size == 19 else ";B[mm]"
        source = f"SO[OGS]XOGSID[{day}]"
        name = f"ogs-{day}"
        if size == 9:
            body = "".join(
                f";{'BW'[i % 2]}[{'' if move == 'pass' else move}]" for i, move in enumerate(MOVES)
            )
        if day > 4 and size != 19:
            source = "SO[Goban Offline]" if size == 9 else "SO[Goban Remote]"
            name = f"local-aaaaaaaaaaaa40008000{day:012d}"
        players = "PB[Jun]BR[3d]PW[Lee]WR[1d]" if day <= 4 or size == 19 else "PB[You]PW[Engine]"
        result = {9: "W+2.5", 13: "B+R", 19: "W+T"}[size]
        sgf = (
            f"(;FF[4]GM[1]CA[UTF-8]SZ[{size}]XGOBANPL[{body.count(';')}]{players}"
            f"DT[2026-04-{day:02}]{source}RU[Chinese]KM[7.5]RE[{result}]PL[B]{body})"
        )
        (directory / f"{name}.sgf").write_text(sgf)
    return directory / "ogs-4.sgf"


async def navigate(client: Client, step: str, ply: int) -> None:
    cells = ["0"] * 81
    last = -1
    message = "Start position"
    for i, move in enumerate(MOVES[:ply]):
        last = -1 if move == "pass" else decode(move, 9)
        if last >= 0:
            cells[last] = "12"[i % 2]
        if i == 2:
            cells[0] = "0"  # A9 captured at move three.
        vertex = "pass" if last < 0 else gtp_vertex(last, 9)
        message = f"Last: {'White' if i % 2 else 'Black'} {vertex}"
    controls = {label: ply > 0 for label in ("First", "−10", "Previous")}
    controls.update({label: ply < len(MOVES) for label in ("Next", "+10", "Last")})
    await client.ui(
        "review",
        ply=ply,
        stones="".join(cells),
        last=last,
        message=message,
        controls=controls,
        absentLabels=["Pass", "Play", "Resign", "Undo", "Reconnect"],
        absentObjects=["clockDigits", "clockDetail"],
        photo=f"move-{ply}",
        **({"step": step} if step else {}),
    )
    await client.ui("inspect", text=f"Move {ply} / {len(MOVES)}")
    await client.ui("inspect", text="White to play" if ply % 2 else "Black to play")


async def exercise(host: str, app: str) -> None:
    data = Path(os.environ["GOBAN_OFFLINE_DIR"]) / "synthetic"
    data.mkdir()
    (data / "preferences.json").write_text('{"tap-to-play":true}')
    async with process(
        host, "library-acceptance", app, GOBAN_OFFLINE_DIR=str(data), GOBAN_TEST_PLAYER="library"
    ) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("inspect", label="Game Library", photo="menu")
        await ui("button", label="Game Library")
        await ui("inspect", text="No saved games yet.", photo="empty")
        await ui("button", label="Back to main lobby")
        damaged = seed(data / "library")
        await ui("button", label="Game Library")
        await ui("row", index=0, texts=["2026-04-12", "Offline", "9×9", "W+2.5"])
        await ui("row", index=1, texts=["2026-04-11", "Remote engine", "13×13", "B+R"])
        await ui("row", index=7, texts=["2026-04-05"])
        await ui("inspect", text="Page 1 of 2", controls={"Previous": False}, photo="list")
        await ui("button", label="Next")
        await ui("inspect", text="Page 2 of 2", controls={"Next": False})
        await ui("row", index=0, texts=["Jun [3d]", "Lee [1d]", "OGS", "19×19", "W+T"])
        damaged.write_text("truncated")
        await ui("open-saved", index=0)
        await ui(
            "inspect",
            text="Could not open this game. Try again or choose another game.",
            photo="error",
        )
        await ui("open-saved", index=1)
        await navigate(client, "", 13)
        await ui("gesture", point=40)
        await navigate(client, "", 13)
        for step, ply in [
            ("−10", 3),
            ("Next", 4),
            ("Previous", 3),
            ("Previous", 2),
            ("First", 0),
            ("+10", 10),
            ("Last", 13),
        ]:
            await navigate(client, step, ply)
        for slot, size in [(2, 13), (3, 19)]:
            await ui("button", label="Back to library")
            await ui("inspect", text="Page 2 of 2")
            await ui("open-saved", index=slot)
            client.size = size
            await ui(
                "review",
                ply=1,
                last=size * size - 1,
                stones="0" * (size * size - 1) + "1",
                message=f"Last: Black {gtp_vertex(size * size - 1, size)}",
                photo=str(size),
            )
        await ui("button", label="Back to library")
        await ui("inspect", text="Page 2 of 2")
        await ui("button", label="Previous")
        await ui("inspect", text="Page 1 of 2")
        await ui("button", label="Back to main lobby")
        await ui("button", label="Offline game")
        await ui("button", label="9×9")
        await ui("button", label="Start game")
        client.size = 9
        await ui("board", ply=0, stones="0" * 81, mine=True, photo="new-game")
        await ui("gesture", point=40)
        await ui("inspect", label="Undo", photo="playing")
        await ui("quit")
    print("PASS Game Library: pagination, recovery, review pixels and return to offline play")


if __name__ == "__main__":
    asyncio.run(exercise(sys.argv[1], sys.argv[2]))
