"""Play back private, synthetic games through the packaged UI, then start GNU Go."""

import asyncio
import json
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


async def navigate(client: Client, step: str, ply: int, photo: str | None = None) -> None:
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
        absentLabels=["Play", "Resign", "Undo", "Reconnect", "Save variation"],
        absentObjects=["clockDigits", "clockDetail"],
        photo=photo or f"move-{ply}",
        **({"step": step} if step else {}),
    )
    await client.ui("inspect", text=f"Move {ply} / {len(MOVES)}")
    await client.ui("inspect", text="White to play" if ply % 2 else "Black to play")


async def variation_position(
    client: Client, line: str, step: str = "", *, choices: str = ""
) -> None:
    cells = ["0"] * 81
    for stone, points in [("1", "bc cb dc"), ("2", "cc bd dd ce")]:
        for point in points.split():
            cells[decode(point, 9)] = stone
    moves = line.split()
    last = -1
    for i, move in enumerate(moves):
        last = -1 if move == "pass" else decode(move, 9)
        if last >= 0:
            cells[last] = "12"[i % 2]
        if move == "cd":
            cells[decode("cc", 9)] = "0"
    vertex = "pass" if last < 0 else gtp_vertex(last, 9)
    await client.ui(
        "review",
        ply=len(moves),
        stones="".join(cells),
        last=last,
        message=f"Last: {'Black' if len(moves) % 2 else 'White'} {vertex}",
        markers={
            decode(move, 9): chr(ord("A") + i)
            for i, move in enumerate(choices.split())
            if move != "pass"
        },
        annotations={decode("ha", 9): "triangle"} if moves == ["ia", "ha"] else {},
        absentLabels=["Play", "Resign", "Undo"],
        **({"step": step} if step else {}),
    )


async def variations(host: str, app: str, data: Path) -> None:
    library = data / "library"
    library.mkdir(parents=True)
    path = library / "ogs-7.sgf"
    prefix = (
        "(;FF[4]GM[1]CA[UTF-8]SZ[9]XGOBANPL[4]PB[Jun]BR[3d]PW[Lee]WR[1d]"
        "DT[2026-04-07]SO[OGS]XOGSID[7]RU[Chinese]KM[7.5]RE[W+2.5]PL[B]"
        "AB[cb][bc][dc]AW[cc][bd][dd][ce]C[shape];B[ia];W[ha]TR[ha]"
    )
    played = ";B[ii];W[hi]C[result]LB[hi:A]"
    original = prefix + played + ")"
    path.write_text(original)
    env = {"GOBAN_OFFLINE_DIR": str(data), "GOBAN_TEST_PLAYER": "variations"}
    fork = "ia ha"
    end = fork + " ii hi"
    capture = fork + " cd"
    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("open-saved", index=0)
        await variation_position(client, end)
        await variation_position(client, fork + " ii", "Previous")
        await variation_position(client, fork, "Previous")
        await ui("inspect", label="Pass", absentLabels=["Step back", "Save variation"])
        await ui("gesture", phase="press", point=40, preview=40)
        await ui("gesture", phase="release", point=-1)
        await variation_position(client, fork)
        await ui("gesture", point=decode("cd", 9))
        await variation_position(client, capture)
        await ui("gesture", point=decode("cc", 9))
        await ui("inspect", text="Ko: immediate recapture is not allowed")
        await variation_position(client, capture)
        await variation_position(client, fork, "Step back")
        await ui("inspect", label="Next", absentLabels=["Save variation"])
        await ui("gesture", phase="press", point=40, preview=40)
        await ui("gesture", phase="drag", point=decode("cd", 9), preview=decode("cd", 9))
        await ui("gesture", phase="release", point=decode("cd", 9))
        await variation_position(client, capture)
        await ui("button", label="Back to library")
        await ui("inspect", text="Discard unsaved moves?")
        await ui("button", label="Keep trying")
        await ui(
            "inspect",
            label="Pass",
            absentLabels=["Discard and exit"],
            text="UNSAVED VARIATION   /   +1",
        )
        await variation_position(client, capture + " pass", "Pass")
        await ui("inspect", label="Save variation", photo="trial")

        # Keep the file readable but prevent replacement, including when run as root.
        moved = data / "held"
        library.rename(moved)
        library.symlink_to(moved.resolve(), target_is_directory=True)
        await ui("button", label="Save variation")
        await ui("inspect", text="Could not save variation. Try again or discard.")
        assert path.read_text() == original
        await variation_position(client, capture + " pass")
        library.unlink()
        moved.rename(library)
        await ui("button", label="Save variation")
        await ui("inspect", label="Return to main line")
        await variation_position(client, capture, "Previous")
        await ui("gesture", point=40)
        await variation_position(client, capture + " ee")
        await ui("button", label="Save variation")
        await ui("inspect", label="Return to main line")
        await variation_position(client, fork, "Return to main line", choices="ii cd")

        # Both a marked capture and a marked pass navigate without writing.
        before = path.read_bytes()
        await ui("gesture", point=decode("cd", 9))
        await variation_position(client, capture, choices="pass ee")
        await variation_position(client, capture + " pass", "A: Pass")
        await ui("inspect", label="Return to main line", absentLabels=["Save variation"])
        assert path.read_bytes() == before
        await variation_position(client, fork, "Return to main line", choices="ii cd")
        await ui("gesture", point=0)
        await variation_position(client, fork + " aa")
        await ui("button", label="Save variation")
        await ui("inspect", label="Return to main line")
        lines = "ii cd aa"
        await variation_position(client, fork, "Return to main line", choices=lines)
        await variation_position(client, end, "Last")
        await variation_position(client, end + " pass", "Pass")
        await ui("button", label="Save variation")
        await ui("inspect", label="Return to main line")
        await ui("quit")

    expected = prefix + "(" + played + ";B[])(;B[cd](;W[])(;W[ee]))(;B[aa]))"
    assert path.read_text() == expected
    (data / "preferences.json").write_text('{"tap-to-play":true}')
    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("row", index=0, texts=["Jun [3d]", "Lee [1d]", "W+2.5", "2026-04-07"])
        await ui("open-saved", index=0)
        await variation_position(client, end)
        await ui("inspect", text="Move 4 / 4", controls={"Next": False})
        await variation_position(client, end + " pass", "A: Pass")
        await variation_position(client, end, "Return to main line")
        await variation_position(client, fork + " ii", "Previous")
        await variation_position(client, fork, "Previous", choices=lines)
        await ui("inspect", text="A: Actual game", photo="fork")
        await variation_position(client, fork + " ii", "Next: A")
        await variation_position(client, fork, "Previous", choices=lines)
        await ui("gesture", point=decode("cd", 9))
        await variation_position(client, capture, choices="pass ee")
        await ui("gesture", point=decode("cc", 9))
        await ui("inspect", text="Ko: immediate recapture is not allowed", absentLabels=["Discard"])
        await variation_position(client, capture, choices="pass ee")
        await ui("gesture", point=40)
        await variation_position(client, capture + " ee")
        await ui("gesture", point=0)
        await variation_position(client, capture + " ee aa")
        await variation_position(client, capture + " ee", "Discard")
        await variation_position(client, capture, "Previous", choices="pass ee")
        await variation_position(client, fork, "Previous", choices=lines)
        await variation_position(client, capture, "Next: B", choices="pass ee")
        await ui(
            "inspect",
            label="Return to main line",
            controls=dict.fromkeys(["First", "−10", "Previous", "Next: B", "+10", "Last"], True),
            absentLabels=["Save variation", "Discard", "Step back"],
            photo="saved",
        )
        await variation_position(client, capture + " ee", "Next: B")
        await variation_position(client, capture, "Previous", choices="pass ee")
        await variation_position(client, capture + " pass", "A: Pass")
        await variation_position(client, fork, "Return to main line", choices=lines)
        await ui("gesture", point=0)
        await variation_position(client, fork + " aa")
        await variation_position(client, fork, "Previous", choices=lines)
        await variation_position(client, fork + " aa", "Next: C")
        await variation_position(client, fork, "Previous", choices=lines)
        await ui("gesture", point=decode("ii", 9))
        await variation_position(client, fork + " ii")
        await variation_position(client, end, "Last")
        await ui("inspect", text="Move 4 / 4", absentLabels=["Return to main line"])
        await ui("quit")
    assert path.read_text() == expected
    print(
        "PASS review variations: ko, exit, retry, siblings, nested and endpoint lines after restart"
    )

    # The same first move can have separate annotated subtrees in an imported record.
    imported = prefix + "(;B[ii];W[hi])(;B[];W[gi])(;B[ii]C[another];W[fi])(;B[];W[ei]))"
    path.write_text(imported)
    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("open-saved", index=0)
        await variation_position(client, end)
        await variation_position(client, fork + " ii", "Previous", choices="hi fi")
        await variation_position(client, fork, "Previous", choices="ii pass")
        await ui("inspect", label="B: Pass", controls={"Next: A": True})
        await ui("gesture", point=decode("ii", 9))
        await variation_position(client, fork + " ii", choices="hi fi")
        await ui("inspect", text="A: Actual game", controls={"Next: A": True})
        await ui("gesture", point=decode("fi", 9))
        await variation_position(client, fork + " ii fi")
        await variation_position(client, fork + " ii", "Return to main line", choices="hi fi")
        await variation_position(client, end, "Next: A")
        await variation_position(client, fork + " ii", "Previous", choices="hi fi")
        await variation_position(client, fork, "Previous", choices="ii pass")
        await variation_position(client, fork + " pass", "B: Pass", choices="gi ei")
        await ui("gesture", point=decode("ei", 9))
        await variation_position(client, fork + " pass ei")
        await variation_position(client, fork + " pass", "Previous", choices="gi ei")
        await variation_position(client, fork + " pass ei", "Next: B")
        await variation_position(client, fork, "Return to main line", choices="ii pass")
        assert path.read_text() == imported
        await variation_position(client, fork + " pass", "B: Pass", choices="gi ei")
        await ui("gesture", point=40)
        await variation_position(client, fork + " pass ee")
        await ui("button", label="Save variation")
        await ui("inspect", label="Previous")
        await ui("quit")
    edited = prefix + "(;B[ii];W[hi])(;B[];W[gi])(;B[ii]C[another];W[fi])(;B[](;W[ei])(;W[ee])))"
    assert path.read_text() == edited
    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("open-saved", index=0)
        await variation_position(client, end)
        await variation_position(client, fork + " ii", "Previous", choices="hi fi")
        await variation_position(client, fork, "Previous", choices="ii pass")
        await variation_position(client, fork + " pass", "B: Pass", choices="gi ei ee")
        await ui("inspect", label="Next: A", photo="shared")
        await ui("gesture", point=40)
        await variation_position(client, fork + " pass ee")
        await ui("inspect", label="Return to main line", absentLabels=["Save variation"])
        await ui("quit")
    assert path.read_text() == edited
    print("PASS imported variations: shared prefixes, divergence, save and restart")


async def annotations(host: str, app: str, data: Path) -> None:
    library = data / "library"
    library.mkdir(parents=True)
    path = library / "ogs-2.sgf"
    header = "(;FF[4]GM[1]CA[UTF-8]"
    terms = "RU[Chinese]KM[7.5]RE[W+2.5]PL[B]"
    original = (
        header
        + "SZ[9]XGOBANPL[2]PB[Jun]PW[Lee]DT[2026-04-02]SO[OGS]XOGSID[2]"
        + terms
        + "C[Setup];B[bb]C[Fork]CR[dd](;W[cc]C[Played])(;W[dd]LB[dd:A])(;W[ee]C[Sibling]SQ[ee]))"
    )
    path.write_text(original)
    for size, day, move in [(13, 1, "mm"), (19, 3, "ss")]:
        (library / f"ogs-{day}.sgf").write_text(
            f"{header}SZ[{size}]XGOBANPL[1]PB[Jun]PW[Lee]DT[2026-04-0{day}]SO[OGS]XOGSID[{day}]"
            f"{terms};B[{move}]C[{size}×{size}]TR[{move}])"
        )
    (data / "preferences.json").write_text('{"tap-to-play":true}')
    env = {"GOBAN_OFFLINE_DIR": str(data), "GOBAN_TEST_PLAYER": "annotations"}
    comment = "読み筋 [ko] \\ tesuji\nReview the corner."
    top = ["Cancel", "Save", "Done", "Clear comment"]
    nav = ["Previous", "Next", "Back to library", "Return to main line", "Pass"]
    black, white, empty, extra = (decode(p, 9) for p in ["bb", "dd", "ff", "gg"])

    async def position(
        client: Client,
        move: str = "dd",
        *,
        marks: dict[int, str] | None = None,
        note: str | None = None,
        photo: str | None = None,
    ) -> None:
        cells = ["0"] * 81
        cells[black] = "1"
        last = decode(move, 9) if move else black
        if move:
            cells[last] = "2"
        await client.ui(
            "review",
            ply=2 if move else 1,
            stones="".join(cells),
            last=last,
            message=f"Last: {'White' if move else 'Black'} {gtp_vertex(last, 9)}",
            annotations=marks or {},
            markers={} if move else {decode("cc", 9): "A", white: "B", decode("ee", 9): "C"},
            **({"photo": photo} if photo else {}),
        )
        if note is not None:
            await client.ui("inspect", text=note)

    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("open-saved", index=1)
        await position(client, "cc", note="Played")
        header = ["Annotate", "Back to library"]
        await ui("inspect", headerActions=header)
        await ui("button", label="Previous")
        await position(client, "", marks={white: "circle"}, note="Fork", photo="fork")
        await ui("inspect", text="A: Actual game", headerActions=header)
        await ui("tap-marker-corner", point=white)
        await position(client, note="No comment")
        await ui("inspect", absentLabels=["Save variation"], label="Return to main line")
        await ui("button", label="Annotate")
        await ui("inspect", label="Save", absentLabels=nav, controls={"Cancel": True})
        for point in [black, white, empty]:
            await ui("gesture", point=point)
        await position(client, marks=dict.fromkeys([black, white, empty], "triangle"))
        await ui("button", label="Circle")
        await ui("gesture", point=black)
        await ui("button", label="Square")
        await ui("gesture", point=empty)
        await ui("button", label="Cross")
        await ui("gesture", point=white)
        await ui("gesture", point=white)  # Same tool toggles off, even on a stone.
        await position(client, marks={black: "circle", empty: "square"})
        await ui("gesture", point=white)
        await ui("button", label="Triangle")
        await ui("gesture", phase="press", point=empty)
        await ui("gesture", phase="drag", point=extra)
        await ui("gesture", phase="release", point=extra)
        marks = {black: "circle", white: "cross", empty: "square", extra: "triangle"}
        await position(client, marks=marks)
        await ui("button", label="Edit comment")
        await ui(
            "comment",
            insert=comment,
            text=comment,
            topActions=top,
            absentLabels=nav,
            photo="comment-editor",
        )
        await ui("button", label="Done")
        await position(client, marks=marks, note=comment, photo="edit")

        # A readable directory with no write permission fails during atomic publication.
        # Root bypasses mode bits; in that environment fail the stable-directory check.
        root = os.geteuid() == 0
        held = data / "held"
        if root:
            library.rename(held)
            library.symlink_to(held.resolve(), target_is_directory=True)
        else:
            library.chmod(0o500)
        try:
            await ui("button", label="Save")
            await ui("inspect", text="Could not save annotations. Try again or cancel.")
            assert path.read_text() == original
            await position(client, marks=marks)
            await ui("button", label="Edit comment")
            await ui("comment", text=comment, topActions=top, absentLabels=nav)
        finally:
            if root:
                library.unlink()
                held.rename(library)
            else:
                library.chmod(0o700)
        await ui("button", label="Save")  # Also works with the editor focused.
        await ui(
            "inspect",
            label="Read comment",
            controls={"Previous": True, "Return to main line": True},
        )
        await position(client, marks=marks, note=comment, photo="saved")
        saved = original.replace(
            "W[dd]LB",
            "W[dd]C[読み筋 [ko\\] \\\\ tesuji\nReview the corner.]CR[bb]MA[dd]SQ[ff]TR[gg]LB",
        )
        assert path.read_text() == saved

        await ui("button", label="Annotate")
        await ui("button", label="Erase")
        await ui("gesture", point=empty)
        await position(client, marks={p: m for p, m in marks.items() if p != empty})
        await ui("button", label="Edit comment")
        await ui("button", label="Clear comment")
        await ui("comment", insert="Discard this", text="Discard this")
        await ui("button", label="Cancel")
        await ui("inspect", label="Read comment")
        await position(client, marks=marks, note=comment)
        assert path.read_text() == saved

        await ui("button", label="Previous")
        await position(client, "", marks={white: "circle"}, note="Fork")
        await ui("gesture", point=decode("ee", 9))
        await position(client, "ee", marks={decode("ee", 9): "square"}, note="Sibling")
        await ui("button", label="Back to library")
        for index, size in [(0, 19), (2, 13)]:
            await ui("open-saved", index=index)
            client.size = size
            point = size * size - 1
            await ui(
                "review",
                ply=1,
                last=point,
                stones="0" * point + "1",
                message=f"Last: Black {gtp_vertex(point, size)}",
                annotations={point: "triangle"},
            )
            await ui("inspect", text=f"{size}×{size}")
            await ui("button", label="Back to library")
        await ui("inspect", screen="library")
        await ui("quit")

    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("open-saved", index=1)
        await position(client, "cc", note="Played")
        await ui("button", label="Previous")
        await ui("gesture", point=white)
        await position(client, marks=marks, note=comment)
        await ui("button", label="Read comment")
        await ui(
            "comment", text=comment, topActions=["Done"], absentLabels=[*nav, "Save", "Cancel"]
        )
        await ui("button", label="Done")
        await ui("button", label="Annotate")
        await ui("button", label="Edit comment")
        await ui("button", label="Clear comment")
        await ui("comment", insert="Revised [ko]", text="Revised [ko]")
        await ui("button", label="Save")
        await ui("inspect", label="Read comment", text="Revised [ko]")
        await ui("button", label="Annotate")
        await ui("button", label="Erase")
        for point in [black, white, empty]:
            await ui("gesture", point=point)
        await ui("button", label="Edit comment")
        await ui("button", label="Clear comment")
        await ui("button", label="Save")
        await ui("inspect", label="Annotate", absentLabels=["Read comment"])
        await position(client, marks={extra: "triangle"}, note="No comment")
        await ui("quit")
    assert path.read_text() == original.replace("W[dd]LB", "W[dd]TR[gg]LB")
    print(
        "PASS annotations: comment input, rendered marks, cancel, sibling nodes, retry and restart"
    )


async def select_count(client: Client, count: int) -> None:
    await client.ui(
        "inspect",
        screen="library",
        text=f"{count} selected   /   Tap games to select or deselect",
        controls={"Delete": count > 0},
        absentLabels=["Confirm delete", "Back to library"],
    )


async def deletion(host: str, app: str, data: Path) -> None:
    data.mkdir()
    library = data / "library"
    seed(library)
    preferences = data / "preferences.json"
    preferences.write_text('{"tap-to-play":true}')
    unrelated = library / "unrelated.sgf"
    unrelated.write_text("not a saved game")
    records = {path.name: path.read_bytes() for path in library.glob("*.sgf")}

    def check_files() -> None:
        actual = {path.name: path.read_bytes() for path in library.iterdir() if path.is_file()}
        assert actual == records
        assert preferences.read_text() == '{"tap-to-play":true}'

    host_env = {"GOBAN_OFFLINE_DIR": str(data), "GOBAN_TEST_PLAYER": "delete"}
    async with process(host, "library-acceptance", app, **host_env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        await ui("button", label="Select")
        await select_count(client, 0)
        await ui("button", label="Delete", includeDisabled=True)
        await select_count(client, 0)
        await ui("open-saved", index=0)
        await select_count(client, 1)
        await ui("open-saved", index=0)
        await select_count(client, 0)
        await ui("open-saved", index=0)
        await ui("button", label="Cancel")
        await ui(
            "inspect", screen="library", label="Select", absentLabels=["Delete", "Confirm delete"]
        )
        check_files()
        await ui("open-saved", index=0)
        await ui("inspect", screen="review")
        await ui("button", label="Back to library")

        await ui("button", label="Select")
        await select_count(client, 0)
        await ui("open-saved", index=0)
        await select_count(client, 1)
        await ui("row", index=0, texts=["✓", "2026-04-12"])
        await ui("button", label="Delete")
        await ui("inspect", text="Delete You vs Engine?", controls={"Confirm delete": True})
        await ui("open-saved", index=0)  # Outside the modal: must not open or uncheck.
        check_files()
        await ui("button", label="Keep games")
        await ui("inspect", label="Delete")
        await select_count(client, 1)
        check_files()
        await ui("button", label="Delete")
        await ui("button", label="Confirm delete")
        await ui("inspect", text="Deleted 1 saved game.", label="Select")
        del records["local-aaaaaaaaaaaa40008000000000000012.sgf"]
        check_files()

        await ui("button", label="Select")
        await select_count(client, 0)
        await ui("row", index=0, texts=["2026-04-11"])
        await ui("open-saved", index=0)
        await select_count(client, 1)
        await ui("button", label="Next")
        await ui("inspect", text="Page 2 of 2")
        for index in range(3):
            await ui("open-saved", index=index)
            await select_count(client, index + 2)
        await ui("button", label="Previous")
        await ui("row", index=0, texts=["✓", "2026-04-11"])
        await ui("inspect", text="Page 1 of 2", photo="selection")
        await ui("button", label="Next")
        await ui("button", label="Delete")
        await ui("inspect", text="Delete 4 saved games?", photo="confirm-delete")
        # A new first row arrives after selection: deleting by current slots would
        # hit a different game. It must survive the exact-ID confirmation.
        records["ogs-20.sgf"] = (
            records["ogs-1.sgf"]
            .replace(b"XOGSID[1]", b"XOGSID[20]")
            .replace(b"2026-04-01", b"2026-04-20")
        )
        (library / "ogs-20.sgf").write_bytes(records["ogs-20.sgf"])
        await ui("button", label="Confirm delete")
        await ui("inspect", text="Deleted 4 saved games.", absentLabels=["Previous", "Next"])
        await ui("row", index=0, texts=["2026-04-20"])
        for name in (
            "local-aaaaaaaaaaaa40008000000000000011.sgf",
            "ogs-3.sgf",
            "ogs-2.sgf",
            "ogs-1.sgf",
        ):
            del records[name]
        check_files()

        await ui("button", label="Select")
        await select_count(client, 0)
        await ui("open-saved", index=0)
        await select_count(client, 1)
        await ui("open-saved", index=1)
        await select_count(client, 2)
        await ui("button", label="Delete")
        await ui("inspect", text="Delete 2 saved games?")
        # Replace a selected SGF with an unrelated directory before confirmation.
        # The basename is not sufficient authority to remove its contents.
        blocked = library / "ogs-20.sgf"
        blocked.rename(data / "moved.sgf")
        blocked.mkdir()
        (blocked / "keep").write_text("unrelated")
        await ui("button", label="Confirm delete")
        await ui("inspect", text="Deleted 1 of 2 selected games. Could not delete 1.")
        await ui("row", index=0, texts=["2026-04-09"])
        await ui("inspect", absentObjects=["gameRow6"])
        assert (data / "moved.sgf").read_bytes() == records.pop("ogs-20.sgf")
        del records["ogs-10.sgf"]
        check_files()
        await ui("quit")

    async with process(host, "library-acceptance", app, **host_env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Game Library")
        for index, day in enumerate(range(9, 3, -1)):
            await ui("row", index=index, texts=[f"2026-04-{day:02}"])
        await ui("inspect", absentObjects=["gameRow6"])
        await ui("button", label="Select")
        await select_count(client, 0)
        for index in range(6):
            await ui("open-saved", index=index)
            await select_count(client, index + 1)
        await ui("button", label="Delete")
        await ui("inspect", text="Delete 6 saved games?")
        await ui("button", label="Confirm delete")
        await ui("inspect", text="No saved games yet.", absentLabels=["Previous", "Next", "Select"])
        await ui("quit")
    records = {unrelated.name: records[unrelated.name]}
    check_files()
    assert (blocked / "keep").read_text() == "unrelated"

    async with process(host, "library-acceptance", app, **host_env) as device:
        ui = Client(device, 9).ui
        await ui("button", label="Game Library")
        await ui("inspect", text="No saved games yet.", absentObjects=["gameRow0"])
        await ui("quit")
    print(
        "PASS Game Library deletion: both cancels, stable IDs across pages, partial failure and restart"
    )


async def stone_jumps(host: str, app: str, data: Path) -> None:
    library = data / "library"
    library.mkdir(parents=True)
    records: dict[Path, bytes] = {}
    for size in (9, 13, 19):
        path = library / f"ogs-{size}.sgf"
        original = (
            f"(;FF[4]GM[1]CA[UTF-8]SZ[{size}]XGOBANPL[4]PB[Jun]PW[Lee]"
            f"DT[2026-04-{size:02}]SO[OGS]XOGSID[{size}]RU[Japanese]KM[6.5]RE[B+R]"
            "AB[cb][bc][dc]AW[cc][bd][dd][ce]PL[B];B[ia];W[ha](;B[ii];W[hi])"
            "(;B[cd];W[](;B[ee];W[ff])(;B[];W[cc];B[];W[];B[cd];W[hh])))"
        )
        path.write_text(original)
        records[path] = original.encode()

    (data / "preferences.json").write_text('{"show-coordinates":true}')
    env = {"GOBAN_OFFLINE_DIR": str(data), "GOBAN_TEST_PLAYER": "stone-jump"}
    async with process(host, "library-acceptance", app, **env) as device:
        client = Client(device, 19)
        ui = client.ui
        await ui("button", label="Game Library")
        for slot, size in enumerate((19, 13, 9)):
            client.size = size
            await ui("open-saved", index=slot)

            def pt(move: str) -> int:
                return decode(move, client.size)

            async def position(
                moves: str,
                total: int | None,
                *,
                next_move: str | None = None,
                markers: dict[int, str] | None = None,
                annotations: dict[int, str] | None = None,
                photo: str | None = None,
            ) -> None:
                cells = ["0"] * (client.size**2)
                for move in ("cb", "bc", "dc"):
                    cells[pt(move)] = "1"
                for move in ("cc", "bd", "dd", "ce"):
                    cells[pt(move)] = "2"
                last = -1
                line = moves.split()
                for i, move in enumerate(line):
                    last = -1 if move == "pass" else pt(move)
                    if last >= 0:
                        cells[last] = "12"[i % 2]
                    if move in ("cd", "cc"):
                        cells[pt("cc" if move == "cd" else "cd")] = "0"
                vertex = "pass" if last < 0 else gtp_vertex(last, client.size)
                await ui(
                    "review",
                    ply=len(line),
                    stones="".join(cells),
                    last=last,
                    message=f"Last: {'Black' if len(line) % 2 else 'White'} {vertex}",
                    controls={next_move: True} if next_move else {},
                    markers=markers or {},
                    annotations=annotations or {},
                    absentLabels=["Play", "Undo", "Resign", "Reconnect"],
                    **({"photo": photo} if photo else {}),
                )
                counter = f"Move {len(line)}" + (f" / {total}" if total is not None else "")
                await ui("inspect", text=counter)

            played = "ia ha ii hi"
            fork = {pt("ii"): "A", pt("cd"): "B"}
            nested = {pt("ee"): "A"}
            branch = "ia ha cd pass pass cc pass pass cd hh".split()

            await position(played, 4)
            for gutter in ("top", "left"):
                await ui("gesture", point=0, gutter=gutter)
                await ui("gesture", phase="press", point=pt("ee"), preview=pt("ee"))
                await ui("gesture", phase="release", point=0, gutter=gutter)
                await position(played, 4)
            for move in ("cc", "hi"):
                await ui("gesture", point=pt(move))  # Setup and current move.
                await position(played, 4)
            for start, via, end in [
                ("ee", "ia", "ia"),  # Empty to stone.
                ("ha", "ia", "ia"),  # Stone to a different stone.
                ("ia", "ee", "ia"),  # Leave and re-enter the same point.
                ("ia", "ee", ""),  # Release off-grid.
            ]:
                await ui(
                    "gesture",
                    phase="press",
                    point=pt(start),
                    preview=pt(start) if start == "ee" else -1,
                )
                await ui(
                    "gesture", phase="drag", point=pt(via), preview=pt(via) if via == "ee" else -1
                )
                await ui("gesture", phase="release", point=pt(end) if end else -1)
                await position(played, 4)

            await ui("gesture", point=pt("ha"))
            await position("ia ha", 4, next_move="Next: A", markers=fork)
            await ui("gesture", point=pt("cd"))  # Choose the saved letter B.
            await position("ia ha cd", 6)
            await ui("button", label="Next")
            await position("ia ha cd pass", 6, next_move="Next: A", markers=nested)
            await ui("button", label="B: Pass")
            await ui("button", label="Last")
            await position(" ".join(branch), 10)
            await ui("gesture", point=pt("cd"))
            await position(" ".join(branch[:9]), 10)
            await ui("button", label="Previous")
            await position(" ".join(branch[:8]), 10)
            await ui("gesture", point=pt("cc"))
            await position(" ".join(branch[:6]), 10)
            await ui("button", label="Previous")
            await position(" ".join(branch[:5]), 10)
            await ui("button", label="Previous")
            await position(" ".join(branch[:4]), 10, next_move="Next: B", markers=nested)
            await ui("gesture", point=pt("cd"))  # Earlier placement, not move 9.
            await position("ia ha cd", 10)
            await ui("gesture", point=pt("ha"))
            await position(
                "ia ha", 10, next_move="Next: B", markers=fork, photo=f"{size}-after-stone-jump"
            )
            await ui("gesture", point=pt("ia"))
            await position("ia", 10)
            await ui("gesture", point=pt("cc"))  # Back to the setup stone, not move 6.
            await position("ia", 10)
            edge = {2: ("Next: B", fork), 4: ("Next: B", nested)}
            for ply in range(2, 11):
                await ui("button", label=edge.get(ply - 1, ("Next", {}))[0])
                next_move, markers = edge.get(ply, (None, None))
                await position(" ".join(branch[:ply]), 10, next_move=next_move, markers=markers)

            await ui("gesture", phase="press", point=pt("ee"), preview=pt("ee"))
            await ui("gesture", phase="drag", point=pt("ff"), preview=pt("ff"))
            await ui("gesture", phase="release", point=pt("ff"))
            trial = " ".join([*branch, "ff"])
            await position(trial, None)
            await ui("gesture", point=pt("ia"))
            await position(trial, None)
            await ui("inspect", text="UNSAVED VARIATION   /   +1", label="Save variation")
            await ui("button", label="Step back")
            await position(" ".join(branch), 10)
            await ui("button", label="Annotate")
            await ui("inspect", label="Save")
            for gutter in ("top", "left"):
                await ui("gesture", point=0, gutter=gutter)
                await ui("gesture", phase="press", point=pt("ia"))
                await ui("gesture", phase="release", point=0, gutter=gutter)
            await position(" ".join(branch), 10)
            await ui("gesture", point=pt("ia"))
            await position(" ".join(branch), 10, annotations={pt("ia"): "triangle"})
            await ui("button", label="Cancel")
            await position(" ".join(branch), 10)
            await ui("button", label="Back to library")
            await ui("inspect", screen="library")
            print(f"PASS {size}×{size} stone jumps, drag cancellation, trial and annotation taps")
        await ui("quit")
    assert {path: path.read_bytes() for path in records} == records


async def exercise(host: str, app: str) -> None:
    data = Path(os.environ["GOBAN_OFFLINE_DIR"]) / "synthetic"
    data.mkdir()
    preferences = data / "preferences.json"
    preferences.write_text('{"tap-to-play":true}')
    host_env = {"GOBAN_OFFLINE_DIR": str(data), "GOBAN_TEST_PLAYER": "library"}
    async with process(host, "library-acceptance", app, **host_env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("inspect", label="Game Library", photo="menu")
        await ui("button", label="Game Library")
        await ui("inspect", text="No saved games yet.", photo="empty")
        await ui("button", label="Back to main lobby")
        damaged = seed(data / "library")
        await ui("button", label="Game Library")
        await ui("button", label="Next")
        await ui("inspect", text="Page 2 of 2")
        await ui("open-saved", index=1)
        await navigate(client, "", 13, photo="coordinates-off")
        await ui("gesture", point=40)
        await ui(
            "inspect", text="Last: White E5", label="Save variation", absent=["A", "J", "9", "1"]
        )
        await navigate(client, "Step back", 13, photo="coordinates-off")
        await ui("button", label="Back to library")
        await ui("button", label="Back to main lobby")
        await ui("button", label="Settings")
        await ui("setting", label="Show coordinates", checked=False)
        for enabled in (True, False, True):
            await ui("setting", label="Show coordinates", checked=enabled, toggle=True)
            assert json.loads(preferences.read_text()) == {
                "tap-to-play": True,
                "show-coordinates": enabled,
            }
        await ui("quit")
    async with process(host, "library-acceptance", app, **host_env) as device:
        client = Client(device, 9)
        ui = client.ui
        await ui("button", label="Settings")
        await ui("setting", label="Show coordinates", checked=True, photo="coordinates-setting")
        await ui("button", label="Back")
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
        await ui("inspect", text="J", absent=["I"])
        await ui("gesture", point=40)
        await ui("inspect", text="Last: White E5", label="Save variation")
        await navigate(client, "Step back", 13)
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
            await ui("inspect", text="N" if size == 13 else "T", absent=["I"])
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
    await deletion(host, app, data.parent / "deletion")
    await variations(host, app, data.parent / "variations")
    await annotations(host, app, data.parent / "annotations")
    await stone_jumps(host, app, data.parent / "stone-jumps")


if __name__ == "__main__":
    asyncio.run(exercise(sys.argv[1], sys.argv[2]))
