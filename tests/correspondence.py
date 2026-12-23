"""One native host, two synthetic accounts. Only the loopback peer owns games."""

from __future__ import annotations

import json
from collections.abc import Awaitable, Mapping
from pathlib import Path
from typing import TYPE_CHECKING, NotRequired, TypedDict, Unpack

if TYPE_CHECKING:
    from asyncio import Future

    from acceptance import DailyClient, Frame, UiValue


class Player(TypedDict):
    id: int
    username: str
    rank: NotRequired[int]
    ranking: NotRequired[int]


class Players(TypedDict):
    black: Player
    white: Player


class TimeControl(TypedDict):
    speed: str
    system: str
    initial_time: NotRequired[int]
    time_increment: NotRequired[int]
    max_time: NotRequired[int]
    main_time: NotRequired[int]
    periods: NotRequired[int]
    period_time: NotRequired[int]


class PlayerTime(TypedDict):
    thinking_time: int
    periods: NotRequired[int]
    period_time: NotRequired[int]


class Clock(TypedDict):
    game_id: int
    current_player: int
    black_player_id: int
    white_player_id: int
    last_move: int
    black_time: PlayerTime
    white_time: PlayerTime
    paused_since: NotRequired[int]
    pause_control: NotRequired[dict[str, bool]]


class GameOptions(TypedDict, total=False):
    initial_state: dict[str, str]
    initial_player: str
    phase: str
    removed: str
    handicap: int
    ranked: bool
    private: bool
    pause_control: dict[str, bool]
    paused_since: int
    pauses_left_7: int


class GameInfo(GameOptions):
    game_id: int
    width: int
    height: int
    players: Players
    black_player_id: int
    white_player_id: int
    time_control: TimeControl


class GameTemplate(GameInfo):
    clock: Clock


class Game(GameTemplate):
    moves: list[str]


class PartialGame(GameInfo, total=False):
    clock: Clock
    moves: list[str]


class OverviewRow(Players):
    id: int
    width: int
    height: int
    json: GameInfo


Overview = list[OverviewRow]
Thumbnails = Mapping[int, str | None]
EventData = Game | Clock | str | Mapping[str, int | str | Mapping[str, int]]


class AutoAdvanceReport(TypedDict):
    subscriptions: list[int]
    moves_received: list[tuple[int, str]]
    checks: list[str]


class ExerciseReport(TypedDict):
    positions_checked: int
    thumbnails_checked: int
    overview_gets: int
    page_sizes: dict[int, list[int]]
    subscriptions: list[int]
    moves_received: list[tuple[int, str]]
    recovery: list[str]
    auto_advance: NotRequired[AutoAdvanceReport]


NOW = 1_800_000_000_000
LONG_NAME = "A very long player name that must not overlap controls"
LONG_WHITE = LONG_NAME + " [1d]"
LONG_BLACK = LONG_NAME + " [17k]"
FISCHER = TimeControl(
    speed="correspondence",
    system="fischer",
    initial_time=259200,
    time_increment=86400,
    max_time=604800,
)
UNTIMED = TimeControl(speed="correspondence", system="none")


def cells(size: int, *, black: str = "", white: str = "", last: str = "") -> str:
    """Expected stones from named points, without replaying the server history."""
    board = ["0"] * (size * size)

    def point(pair: str) -> int:
        x, y = (ord(c) - ord("a") for c in pair)
        assert 0 <= x < size and 0 <= y < size, pair
        return y * size + x

    for color, points in (("1", black), ("2", white)):
        for i in range(0, len(points), 2):
            index = point(points[i : i + 2])
            assert board[index] == "0", points
            board[index] = color
    if last:
        index = point(last)
        assert board[index] != "0", last
        board[index] = str(int(board[index]) + 2)
    return "".join(board)


def game_template() -> GameTemplate:
    # Both scenarios replace the fixture's coordinate pairs with encoded moves.
    return json.loads(Path("tests/fixtures/game.json").read_text())


def roster() -> dict[int, Game]:
    fixture = game_template()

    def game(
        number: int,
        name: str,
        size: int = 9,
        moves: tuple[str, ...] = ("dd",),
        *,
        control: TimeControl = FISCHER,
        white_hours: int = 87,
        **fields: Unpack[GameOptions],
    ) -> Game:
        players = Players(black=Player(id=7, username="Black"), white=Player(id=9, username=name))
        clock: Clock = {
            **fixture["clock"],
            "game_id": number,
            "current_player": 9 if len(moves) % 2 else 7,
            "last_move": NOW - 1_800_000,
            "black_time": {"thinking_time": 62 * 3600},
            "white_time": {"thinking_time": white_hours * 3600},
        }
        return {
            **fixture,
            "game_id": number,
            "width": size,
            "height": size,
            "moves": list(moves),
            "players": players,
            "time_control": control,
            "clock": clock,
            **fields,
        }

    entries = [
        game(
            60, "Cedar", 9, ("aa", "ii"), private=True, paused_since=NOW - 3600000, pauses_left_7=1
        ),
        game(61, "Birch [1d]", 9, ("cc", "ga", "hh"), ranked=True, white_hours=75),
        game(62, LONG_NAME, 13, ("aa", "mm", "..", ".."), phase="stone removal", removed="aa"),
        game(63, "Maple", 19, ("dp", "pp"), control=UNTIMED),
        game(
            64,
            "Aspen",
            13,
            ("kk", "cc"),
            initial_state={"black": "dj", "white": "jd"},
            pause_control={"system": True},
            paused_since=NOW,
        ),
        game(65, "Willow"),
        game(66, "Elm", moves=(), handicap=2, initial_player="white"),
        # Black surrounds the white corner stone at aa with ab and ba.
        game(67, "Pine", moves=("ab", "aa", "ba")),
        game(68, "Ash", 11),
        game(69, "Alder"),
        game(70, "Finished", phase="finished"),
        game(71, "Live", 19, control=fixture["time_control"]),
    ]
    games = {g["game_id"]: g for g in entries}
    # Exercise OGS's implicit fixed handicap layout with no move marker.
    del games[66]["initial_state"]
    games[66]["clock"]["current_player"] = 9
    games[61]["clock"]["paused_since"] = NOW - 3600000
    games[61]["players"]["black"].update(username=LONG_NAME, rank=13)
    for number in (61, 62, 71):
        games[number]["players"]["white"]["rank"] = 30
    return games


def snapshot(games: Mapping[int, GameInfo]) -> Overview:
    return [
        OverviewRow(id=i, width=g["width"], height=g["height"], json=g, **g["players"])
        for i, g in games.items()
    ]


def append(game: Game, move: str) -> None:
    game["moves"].append(move)
    game["clock"].update(current_player=9 if len(game["moves"]) % 2 else 7, last_move=NOW)


async def exercise(client: DailyClient) -> ExerciseReport:
    ui = client.ui
    games: dict[int, Game] = roster()
    positions = 0
    thumbnails = 0
    cedar = cells(9, black="aa", white="ii", last="ii")
    birch = cells(9, black="cchh", white="ga", last="hh")
    scoring = cells(13, black="aa", white="mm")
    maple = cells(19, black="dp", white="pp", last="pp")
    aspen = cells(13, black="djkk", white="jdcc", last="cc")
    one_move = cells(9, black="dd", last="dd")
    handicap = cells(9, black="gccg")
    capture = cells(9, black="abba", last="ba")

    async def button(label: str) -> None:
        await ui("button", label=label)

    async def show(text: str, **checks: UiValue) -> None:
        await ui("inspect", text=text, **checks)

    async def row(index: int, name: str, *labels: str, enabled: bool = True) -> None:
        await ui("row", index=index, texts=[name, *labels], enabled=enabled)

    async def previews(rows: Thumbnails, photo: str | None = None) -> None:
        nonlocal thumbnails
        await ui("thumbnails", rows=rows, **({"photo": photo} if photo else {}))
        thumbnails += sum(position is not None for position in rows.values())

    async def event(name: str, data: EventData) -> None:
        await client.ws.send(json.dumps([name, data]))

    async def emit(i: int, name: str, data: EventData) -> None:
        await event(f"game/{i}/{name}", data)

    async def account(player: int, trigger: Awaitable[None]) -> Future[Overview | None]:
        return await client.exchange(
            trigger, "automatch/list", {}, login=player, fetch=True, ack=False
        )

    async def refresh(label: str, data: Overview | None) -> None:
        request = await client.exchange(button(label), fetch=True)
        request.set_result(data)

    async def open_game(i: int, *, point: list[int] | None = None) -> None:
        game = games[i]
        client.size = game["width"]
        opponent = LONG_WHITE if i == 62 else game["players"]["white"]["username"]
        await ui("inspect", label="Refresh")
        await client.exchange(
            ui("open", opponent=opponent, **({"point": point} if point else {})),
            "game/connect",
            dict(game_id=i, chat=False),
        )
        await emit(i, "gamedata", game)

    async def back(
        i: int, *, before_refresh: Thumbnails | None = None, photo: str | None = None
    ) -> None:
        request = await client.exchange(
            ui("back"), "game/disconnect", dict(game_id=i), ack=False, fetch=True
        )
        if before_refresh is not None:
            await previews(before_refresh, photo)
        request.set_result(snapshot(games))
        await ui("inspect", label="Refresh", absent=["Play", "Accept score", "Confirm resignation"])

    async def board(
        i: int,
        photo: str,
        *,
        pending: list[str] | None = None,
        uncertain: bool = False,
        message: str | None = None,
        locked: bool = False,
        stones: str | None = None,
    ) -> None:
        nonlocal positions
        game = games[i]
        submitted = pending is not None
        moves = pending if pending is not None else game["moves"]
        mine = len(moves) % 2 == 0
        turn = "YOUR TURN" if mine else "THEIR TURN"
        if mine and moves[-1] == "..":
            turn += "   /   OPPONENT PASSED"
        header = f"Connected   /   {turn}   /   {len(moves)} moves"
        black, white = "2d 14h", "3d 15h"
        timing = "Fischer 3d + 1d (max 7d)"
        if i == 61:
            white = "3d 04h"
        if i == 63:
            black = white = timing = "Untimed"
        if uncertain:
            black, white = "? " + black, "? " + white
            message = "Action unconfirmed. Waiting for the OGS position; nothing will be resent."
        elif submitted:
            message = "Waiting for OGS…"
        elif not message:
            rating = "Rated" if i == 61 else "Unrated"
            message = f"{rating}  /  Japanese  /  {timing}  /  H0  /  Komi 6.5"
        playable = mine and not submitted and not locked
        controls = {
            "Back to games": not submitted,
            "Resign": not submitted,
            "Play": False,
            "Pass": playable,
            "Request undo": not submitted,
        }
        await ui(
            "board",
            ply=len(moves),
            last=client.point(moves[-1]),
            stones=stones or client.position(moves),
            mine=playable,
            photo=photo,
            header=header,
            message=message,
            controls=controls,
            clocks=[
                [game["players"]["white"]["username"], white, ""],
                [LONG_BLACK if i == 61 else "Black [17k]", black, ""],
            ],
            submitted=submitted,
            uncertain=uncertain,
            **({"lock": "PLAY LOCKED   /   Paused: System"} if locked else {}),
        )
        positions += 1
        if submitted:
            await ui("pending")  # actually tap disabled Back while the peer withholds the position

    async def score(i: int, photo: str) -> None:
        game = games[i]
        await ui(
            "score",
            board=client.position(game["moves"]),
            stones=game.get("removed", ""),
            photo=photo,
            blackTotal="0",
            whiteTotal="175.5" if i == 62 else "6.5",
            controls={"Accept score": True, "Reject & resume": True, "Back to games": True},
            absent=["Play", "Pass"],
        )

    async def submit(i: int, move: str, ack: bool = True) -> None:
        await client.exchange(
            ui("move", point=client.point(move)), "game/move", dict(game_id=i, move=move), ack=ack
        )

    async def broadcast(i: int, move: str) -> None:
        append(games[i], move)
        await emit(i, "move", dict(move_number=len(games[i]["moves"]), move=move))
        await emit(i, "clock", games[i]["clock"])

    await button("Settings")
    await ui("setting", label="Auto-advance", checked=False)
    await button("Back")
    await ui("inspect", label="Sign in with OGS", absent=["Correspondence"])
    request = await account(7, button("Sign in with OGS"))
    request.set_result([])
    await show("Black [17k]", absentLabels=["Correspondence"])
    await show(
        "No current correspondence games.",
        controls={"Play live": True, "Refresh": True},
        absentLabels=["Previous", "Next"],
        absentObjects=["gameRow0"],
        photo="empty",
    )
    # Opening live options and returning must not send a matchmaking request.
    await button("Play live")
    await show("Rated Quick Match", controls={"Find rated game": True}, photo="quick-match")
    await button("Back")
    await show("No current correspondence games.")
    await refresh("Refresh", None)
    await ui("inspect", label="Retry", photo="error")

    # Make ID order disagree with deadline order, and waiting deadlines
    # earlier than every attention deadline. Check every visible slot.
    standard_games = games
    games = {}
    for i in range(100, 118):
        waiting = i >= 116
        base = standard_games[65 if waiting else 60]
        clock: Clock = {**base["clock"], "game_id": i}
        side = "white_time" if waiting else "black_time"
        clock[side] = {"thinking_time": (130 - i if waiting else 200 - i) * 3600}
        games[i] = {
            **base,
            "game_id": i,
            "clock": clock,
            "players": {**base["players"], "white": {"id": 9, "username": f"Game {i}"}},
        }
        games[i].pop("paused_since", None)

    await refresh("Retry", snapshot({i: games[i] for i in range(100, 107)}))
    await show(
        "7 need attention   /   7 total",
        absentLabels=["Previous", "Next"],
        absentObjects=["gameRow7"],
        photo="seven-games",
    )
    for slot, i in enumerate(range(106, 99, -1)):
        await row(slot, f"Game {i}", "Your turn")

    await refresh("Refresh", snapshot({i: games[i] for i in range(100, 108)}))
    await show(
        "Page 1 of 2", controls={"Previous": False, "Next": True}, absentObjects=["gameRow7"]
    )
    for slot, i in enumerate(range(107, 100, -1)):
        await row(slot, f"Game {i}")
    await button("Next")
    await show(
        "Page 2 of 2",
        controls={"Previous": True, "Next": False},
        absentObjects=["gameRow1"],
        photo="eight-games-last-page",
    )
    await row(0, "Game 100")
    await button("Previous")

    await refresh("Refresh", snapshot(games))
    for page, expected in enumerate(
        (range(115, 108, -1), range(108, 101, -1), (101, 100, 117, 116)), start=1
    ):
        await show(
            f"Page {page} of 3",
            controls={"Previous": page > 1, "Next": page < 3},
            absentObjects=[f"gameRow{len(expected)}"],
            photo=f"eighteen-games-page-{page}",
        )
        for slot, i in enumerate(expected):
            await row(slot, f"Game {i}", "Waiting" if i >= 116 else "Your turn")
        if page < 3:
            await button("Next")

    await open_game(101)
    await ui("inspect", label="Pass")
    await ui("preview", point=40, controls={"Play": True, "Cancel": True})
    await back(101)
    await show("Page 3 of 3")
    await row(0, "Game 101")
    await open_game(100)
    await ui("inspect", label="Pass")
    await ui("preview", point=40, controls={"Play": True, "Cancel": True})
    for i in range(107, 118):
        await event("active_game", dict(id=i, phase="finished"))
        del games[i]
    await back(100)
    await show("7 need attention   /   7 total", absentLabels=["Previous", "Next"], photo="clamped")
    await row(0, "Game 106")

    games = standard_games
    await refresh("Refresh", snapshot(games))
    await show(
        "4 need attention   /   10 total", absent=["Live [1d]", "Finished", "Open", "Resume"]
    )
    await row(0, "Cedar", "Your turn", "Black   ·   9×9   ·   Move 2   ·   Unrated", "2d 13h")
    await row(1, LONG_WHITE, "Needs scoring")
    await row(2, "Maple", "Untimed")
    await row(3, "Aspen", "Paused")
    await row(4, "Birch [1d]", "Waiting", "Black   ·   9×9   ·   Move 3   ·   Rated", "3d 2h")
    await row(5, "Willow", "Waiting")
    await row(6, "Elm", "Waiting")
    await show("Page 1 of 2", controls={"Previous": False, "Next": True})
    await previews(
        {0: cedar, 1: scoring, 2: maple, 3: aspen, 4: birch, 5: one_move, 6: handicap}, "games"
    )
    await button("Next")
    await row(0, "Pine", "Waiting")
    await row(1, "Ash", "Unsupported board size · Use OGS", enabled=False)
    await row(2, "Alder", "Waiting")
    await show(
        "Page 2 of 2",
        controls={"Previous": True, "Next": False, "Resume live game": True},
        absent=["Live [1d]", "Finished", "Open", "Resume"],
        absentLabels=["Find rated game"],
    )
    await previews({0: capture, 1: None, 2: one_move, 3: None}, "more")
    await button("Resume live game")
    await row(0, "Live [1d]", "Resume")
    await show("1 to resume", absent=["Cedar"], absentLabels=["Find rated game"], photo="live")
    await button("Back")
    await show("Page 2 of 2")
    await button("Previous")
    await show("Page 1 of 2")
    await refresh("Refresh", None)
    await ui("inspect", label="Retry")
    await row(0, "Cedar", "Your turn")
    await previews({0: cedar, 1: scoring, 2: maple}, "stale")
    await refresh("Retry", snapshot(games))
    await ui("inspect", label="Refresh")

    # Wait for both account events to render *before* returning the older GET.
    request = await client.exchange(button("Refresh"), fetch=True)
    await show("Loading games…", controls={"Refresh": False})
    await event(
        "active_game",
        dict(
            id=65,
            move_number=2,
            player_to_move=7,
            paused_since=NOW - 3600000,
            white=dict(id=9, rank=29),
        ),
    )
    await event("active_game", dict(id=66, phase="finished"))
    await show("5 need attention   /   9 total", controls={"Refresh": False}, absent=["Elm"])
    request.set_result(snapshot(games))
    await ui("inspect", label="Refresh")
    await show("5 need attention   /   9 total", absent=["Elm"])
    await row(4, "Willow [1k]", "Your turn", "Black   ·   9×9   ·   Move 2   ·   Unrated")
    # The move number advanced without a record. The racing older GET must
    # not restore Willow's old board, or disturb the other four thumbnails.
    await previews({0: cedar, 1: scoring, 2: maple, 3: aspen, 4: None}, "merged")
    append(games[65], "ff")
    del games[66]
    willow = cells(9, black="dd", white="ff", last="ff")
    await refresh("Refresh", snapshot(games))
    await ui("inspect", label="Refresh")
    await row(1, "Willow [1k]", "Your turn")
    await previews({0: cedar, 1: willow, 2: scoring, 3: maple, 4: aspen}, "games-refreshed")
    # No active_game for Pine: only the reconnect overview can repair this row.
    request = await account(7, client.ws.close())
    append(games[67], "gg")
    request.set_result(snapshot(games))
    await show("6 need attention   /   9 total")
    await row(1, "Willow [1k]", "Your turn")
    await row(2, "Pine", "Your turn")
    await previews(
        {0: cedar, 1: willow, 2: cells(9, black="abba", white="gg", last="gg")}, "reconnected"
    )

    await open_game(60, point=[1272, 581])
    await board(60, "turn")
    await ui(
        "preview",
        point=40,
        controls={"Play": True, "Pass": False, "Cancel": True, "Back to games": True},
    )
    await back(60, before_refresh={0: cedar}, photo="back-discarded-preview")
    await open_game(61)
    # Old same-size frames, plus an old payload on the current topic. A new
    # authoritative clock on Birch is the processing barrier before inspection.
    stale_events: list[tuple[str, EventData]] = [
        ("gamedata", games[60]),
        ("move", dict(move_number=4, move="ee")),
        ("clock", games[60]["clock"]),
        ("phase", "stone removal"),
        ("error", {}),
    ]
    for kind, data in stale_events:
        await emit(60, kind, data)
    await emit(61, "move", dict(game_id=60, move_number=4, move="ee"))
    games[61]["clock"]["white_time"]["thinking_time"] = 76 * 3600
    await emit(61, "clock", games[61]["clock"])
    await board(61, "waiting")
    await ui("deny-preview", point=40)
    await button("Resign")
    await ui("inspect", label="Keep playing")
    await back(61)
    await open_game(62)
    await score(62, "daily-score")
    await show(LONG_WHITE)
    await show("Black [17k]")
    await back(62)
    await open_game(64)
    await board(64, "paused", locked=True, stones=cells(13, black="djkk", white="jdcc"))
    await ui("deny-preview", point=84)
    await back(64)

    await open_game(63)
    await board(63, "untimed")
    await submit(63, "ss")
    await board(63, "pending", pending=games[63]["moves"])
    await broadcast(63, "ss")
    await broadcast(63, "..")
    await board(63, "immediate-reply")
    await submit(63, "..")
    await broadcast(63, "..")
    games[63]["phase"] = "stone removal"
    await emit(63, "phase", "stone removal")
    await score(63, "after-pass")
    await back(63)
    await row(4, "Maple", "Needs scoring")
    await previews({4: cells(19, black="dpss", white="pp")}, "games-after-pass")
    await open_game(63)
    await score(63, "reopened-score")
    await back(63)

    await open_game(60)
    await board(60, "discarded-preview")
    for committed, move in [(True, "ee"), (False, "gg")]:
        # The server receives exactly one command. Lose both ACK and broadcast;
        # only a fresh game/connect snapshot can distinguish these two outcomes.
        before = games[60]["moves"].copy()
        await submit(60, move, ack=False)
        if committed:
            append(games[60], move)
        await board(60, f"pending-{move}", pending=before)
        request = await client.exchange(
            client.ws.close(), "game/connect", dict(game_id=60, chat=False), login=7, fetch=True
        )
        await board(60, f"uncertain-{move}", pending=before, uncertain=True)
        request.set_result(snapshot(games))
        await emit(60, "gamedata", games[60])
        note = (
            "Last move confirmed by OGS."
            if committed
            else "Last move not confirmed. Check the board before playing."
        )
        await board(60, f"recovered-{move}", message=note)
        await back(60)
        # The confirmed move puts Cedar last among the waiting games. The
        # opponent's reply later puts it first, and Back preserves the page.
        await button("Next" if committed else "Previous")
        slot = 1 if committed else 0
        await row(
            slot,
            "Cedar",
            "Waiting" if committed else "Your turn",
            f"Black   ·   9×9   ·   Move {3 if committed else 4}   ·   Unrated",
        )
        await previews(
            {
                slot: cells(
                    9,
                    black="aaee",
                    white="ii" if committed else "iibb",
                    last="ee" if committed else "bb",
                )
            },
            f"games-recovered-{move}",
        )
        await open_game(60)
        await board(60, f"reopened-{move}")
        if committed:
            await broadcast(60, "bb")
            await board(60, "opponent-reply")

    # OGS accepted a two-move undo. Its connect reply restores the old
    # position, including the last confirmed stone that preceded the undo.
    await client.exchange(
        emit(60, "undo_accepted", dict(move_number=4, undo_move_count=2)),
        "game/connect",
        dict(game_id=60, chat=False),
    )
    del games[60]["moves"][-2:]
    await emit(60, "gamedata", games[60])
    await board(60, "after-undo")
    await back(60, before_refresh={0: cedar}, photo="games-after-undo")
    await open_game(60)

    await emit(
        60, "removed_stones_accepted", dict(phase="finished", winner=7, outcome="Resignation")
    )
    await show("Black wins · Resignation", controls={"Back to games": True}, photo="daily-result")
    await show("Black [17k]")
    await show("Cedar")
    del games[60]
    await back(60)
    await show("5 need attention   /   8 total", absent=["Cedar", "Elm"], photo="finished-removed")
    await button("Back to main lobby")
    await ui("inspect", label="Sign in with OGS", absent=["Black [17k]", "Correspondence"])
    request = await account(9, button("Sign in with OGS"))
    await show("White")
    await show("Loading games…", absent=["Maple", "Birch", "Open"], controls={"Refresh": False})
    await previews({0: None})
    # The new account first gets an incomplete record for a reused game ID;
    # it must not borrow Alder's position from the previous sign-in.
    other: Game = {
        **games[69],
        "black_player_id": 8,
        "moves": ["fi"],
        "players": {
            "black": {"id": 8, "username": "Spruce", "ranking": 13},
            "white": {"id": 9, "username": "White"},
        },
        "clock": {**games[69]["clock"], "black_player_id": 8},
    }
    incomplete: PartialGame = {**other}
    del incomplete["moves"]
    request.set_result(snapshot({69: incomplete}))
    await show("1 need attention   /   1 total", absent=["Maple", "Birch", "Next"])
    await row(0, "Spruce [17k]", "Your turn", "White   ·   9×9   ·   Move —   ·   Unrated")
    await previews({0: None}, "new-account-incomplete")
    await refresh("Refresh", snapshot({69: other}))
    await row(0, "Spruce [17k]", "Your turn", "White   ·   9×9   ·   Move 1   ·   Unrated")
    await previews({0: cells(9, black="fi", last="fi")}, "new-account")

    # A phase-only account event must hide the dotted play thumbnail even
    # before the in-flight overview returns, and that reply must not restore it.
    request = await client.exchange(button("Refresh"), fetch=True)
    await event("active_game", dict(id=69, phase="stone removal"))
    await row(0, "Spruce [17k]", "Needs scoring")
    await previews({0: None})
    request.set_result(snapshot({69: other}))
    await ui("inspect", label="Refresh")  # Wait for Refresh to be enabled again.
    await row(0, "Spruce [17k]", "Needs scoring")
    await previews({0: None})
    scoring_other: Game = {**other, "phase": "stone removal", "moves": ["fi", "..", ".."]}
    await refresh("Refresh", snapshot({69: scoring_other}))
    await ui("inspect", label="Refresh")
    await previews({0: cells(9, black="fi")}, "phase-refreshed")

    await button("Back to main lobby")
    await ui("inspect", label="Sign in with OGS")
    await ui("quit")
    return ExerciseReport(
        positions_checked=positions,
        thumbnails_checked=thumbnails,
        overview_gets=client.gets,
        page_sizes={0: [], 7: [7], 8: [7, 1], 18: [7, 7, 4]},
        subscriptions=client.opens,
        moves_received=client.moves,
        recovery=["confirmed", "not confirmed"],
    )


async def enable_auto_advance(client: DailyClient, settings: Path) -> None:
    await client.ui("button", label="Settings")
    await client.ui("inspect", text="Correspondence")
    await client.ui(
        "inspect",
        text="After playing, open the next game needing attention or return to the game list.",
    )
    await client.ui(
        "setting", label="Auto-advance", checked=True, toggle=True, photo="auto-advance-setting"
    )
    assert json.loads((settings / "preferences.json").read_text())["auto-advance"] is True
    await client.ui("quit")  # No Back or sign-in needed to persist the change.


async def exercise_auto_advance(client: DailyClient) -> AutoAdvanceReport:
    ui = client.ui
    games = roster()
    games = {i: games[i] for i in (60, 61, 62, 63)}
    source, target, scoring = 60, 63, 62
    del games[source]["paused_since"]
    games[source]["clock"]["black_time"]["thinking_time"] = 3600
    games[target]["time_control"] = FISCHER
    for i in range(80, 88):
        clock: Clock = {
            **games[source]["clock"],
            "game_id": i,
            "black_time": {"thinking_time": 4 * 3600},
        }
        games[i] = {
            **games[source],
            "game_id": i,
            "width": 11,
            "height": 11,
            "clock": clock,
            "players": {**games[source]["players"], "white": {"id": 9, "username": f"Ash {i}"}},
        }

    async def event(name: str, data: EventData) -> None:
        await client.ws.send(json.dumps([name, data]))

    async def emit(i: int, kind: str, data: EventData) -> None:
        await event(f"game/{i}/{kind}", data)

    def connect(i: int) -> tuple[str, dict[str, int | bool]]:
        return ("game/connect", dict(game_id=i, chat=False))

    async def button(label: str) -> None:
        await ui("button", label=label)

    async def board(
        i: int, *, mine: bool, submitted: bool = False, uncertain: bool = False
    ) -> None:
        moves = games[i]["moves"]
        await ui(
            "board",
            ply=len(moves),
            last=client.point(moves[-1]),
            stones=client.position(moves),
            mine=mine,
            submitted=submitted,
            uncertain=uncertain,
        )

    async def open_game(i: int) -> None:
        await client.exchange(
            ui("open", opponent=games[i]["players"]["white"]["username"]), *connect(i)
        )
        await load(i)
        await ui("inspect", label="Pass")

    async def load(i: int) -> None:
        client.size = games[i]["width"]
        await emit(i, "gamedata", games[i])

    async def back(i: int) -> None:
        response = await client.exchange(
            ui("back"), "game/disconnect", dict(game_id=i), ack=False, fetch=True
        )
        response.set_result(snapshot(games))
        await ui("inspect", label="Refresh")

    async def move(i: int, stone: str, *, ack: bool = True) -> Frame:
        return await client.exchange(
            ui("move", point=client.point(stone)), "game/move", dict(game_id=i, move=stone), ack=ack
        )

    async def broadcast(i: int, stone: str) -> None:
        append(games[i], stone)
        await emit(i, "move", dict(move_number=len(games[i]["moves"]), move=stone))
        await emit(i, "clock", games[i]["clock"])

    async def recover(i: int) -> Future[Overview | None]:
        response = await client.exchange(client.ws.close(), *connect(i), login=7, fetch=True)
        await board(i, mine=False, submitted=True, uncertain=True)
        await ui("pending")
        return response

    async def advance(
        i: int, confirmation: Awaitable[None], *, next_game: int | None = None
    ) -> None:
        if next_game is not None:
            await client.exchange(
                confirmation, "game/disconnect", dict(game_id=i), ack=False, then=connect(next_game)
            )
            await load(next_game)
        else:
            response = await client.exchange(
                confirmation, "game/disconnect", dict(game_id=i), ack=False, fetch=True
            )
            response.set_result(snapshot(games))
            await ui(
                "inspect",
                label="Refresh",
                absentLabels=["Back to games", "Play", "Accept score"],
                photo="auto-advance-fallback",
            )

    await button("Settings")
    await ui("setting", label="Auto-advance", checked=True)
    await button("Back")
    response = await client.exchange(
        button("Sign in with OGS"), "automatch/list", {}, login=7, fetch=True, ack=False
    )
    response.set_result(snapshot(games))
    await ui("inspect", text="Page 1 of 2")
    await ui("row", index=0, texts=["Cedar", "Your turn"])
    await ui("row", index=6, texts=["Ash 85", "Unsupported board size · Use OGS"], enabled=False)
    await button("Next")
    await ui("row", index=2, texts=["Maple", "Your turn"])
    await ui("row", index=3, texts=[LONG_WHITE, "Needs scoring"])
    await button("Previous")

    await open_game(source)
    await ui("preview", point=40, controls={"Play": True, "Cancel": True})
    await back(source)
    await open_game(source)
    await move(source, "..")
    await broadcast(source, "..")
    await board(source, mine=False)
    await broadcast(source, "bb")
    await board(source, mine=True)

    frame = await move(source, "ee", ack=False)
    await ui("pending")
    await board(source, mine=False, submitted=True)
    await client.ws.send(json.dumps([frame[2], None, {"message": "rejected"}]))
    await ui("inspect", text="OGS rejected the request. Check the game and try again.")
    await board(source, mine=True)

    await move(source, "ff", ack=False)
    response = await recover(source)
    response.set_result(snapshot(games))
    await load(source)
    await ui("inspect", text="Last move not confirmed. Check the board before playing.")
    await board(source, mine=True)

    await move(source, "gg", ack=False)
    response = await recover(source)
    append(games[source], "gg")
    append(games[source], "cc")  # Conditional reply: Cedar is still first in attention order.
    await client.exchange(load(source), "game/disconnect", dict(game_id=source), ack=False)

    async def release_overview() -> None:
        await ui("inspect", text="Loading games…")
        response.set_result(snapshot(games))

    await client.exchange(release_overview(), *connect(target))
    await load(target)
    await board(target, mine=True)

    # Another client has played Cedar; the next eligible game now needs scoring.
    append(games[source], "hh")
    await event(
        "active_game", dict(id=source, player_to_move=9, move_number=len(games[source]["moves"]))
    )
    await move(target, "ss")
    await board(target, mine=False, submitted=True)  # A success ACK alone isn't a position.
    await advance(target, broadcast(target, "ss"), next_game=scoring)
    game = games[scoring]
    await ui(
        "score",
        board=client.position(game["moves"]),
        stones="aa",
        blackTotal="0",
        whiteTotal="175.5",
        controls={"Accept score": True, "Reject & resume": True},
        photo="auto-advance-scoring",
    )
    await client.exchange(
        button("Accept score"),
        "game/removed_stones/accept",
        dict(game_id=scoring, stones="aa", strict_seki_mode=False),
    )
    await emit(
        scoring, "removed_stones_accepted", dict(phase="finished", winner=9, outcome="175.5 points")
    )
    await ui("inspect", text="White wins · 175.5 points", controls={"Back to games": True})
    del games[scoring]

    append(games[target], "rr")
    await back(scoring)
    await button("Next")
    await open_game(target)
    await move(target, "qq")
    # Unsupported rows still need attention, and the only supported rows are Waiting.
    await advance(target, broadcast(target, "qq"))
    await ui("inspect", text="8 need attention   /   11 total")
    await button("Back to main lobby")
    await ui("inspect", label="Sign in with OGS")
    await ui("quit")
    assert client.moves == [
        (source, ".."),
        (source, "ee"),
        (source, "ff"),
        (source, "gg"),
        (target, "ss"),
        (target, "qq"),
    ]
    return AutoAdvanceReport(
        subscriptions=client.opens,
        moves_received=client.moves,
        checks=[
            "saved across restart",
            "later page",
            "scoring",
            "fallback",
            "pass and back stay manual",
            "ACK only",
            "rejected",
            "recovery absent",
            "recovery confirmed",
        ],
    )
