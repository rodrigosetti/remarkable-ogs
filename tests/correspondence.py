"""One native host, two synthetic accounts. Only the loopback peer owns games."""
import json
from pathlib import Path


NOW = 1_800_000_000_000
LONG_NAME = "A very long player name that must not overlap controls"
LONG_WHITE = LONG_NAME + " [1d]"
LONG_BLACK = LONG_NAME + " [17k]"
FISCHER = dict(speed="correspondence", system="fischer", initial_time=259200,
               time_increment=86400, max_time=604800)
UNTIMED = dict(speed="correspondence", system="none")


def roster():
    fixture = json.loads(Path("tests/fixtures/game.json").read_text())

    def game(number, name, size=9, moves=("dd",), *, control=FISCHER, white_hours=87, **fields):
        players = dict(black=dict(id=7, username="Black"), white=dict(id=9, username=name))
        clock = dict(fixture["clock"], game_id=number, current_player=9 if len(moves) % 2 else 7,
                     last_move=NOW - 1_800_000, black_time=dict(thinking_time=62 * 3600),
                     white_time=dict(thinking_time=white_hours * 3600))
        return dict(fixture, game_id=number, width=size, height=size, moves=list(moves),
                    players=players, time_control=control, clock=clock, **fields)

    games = [
        game(60, "Cedar", 9, ("aa", "ii"), private=True, paused_since=NOW - 3600000, pauses_left_7=1),
        game(61, "Birch [1d]", 9, ("cc", "ga", "hh"), ranked=True, white_hours=75),
        game(62, LONG_NAME, 13, ("aa", "mm", "..", ".."), phase="stone removal", removed="aa"),
        game(63, "Maple", 19, ("dd", "pp"), control=UNTIMED),
        game(64, "Aspen", 13, ("kk", "cc"), pause_control={"system": True}, paused_since=NOW),
        game(65, "Willow"), game(66, "Elm"), game(67, "Pine"), game(68, "Ash", 11),
        game(69, "Alder"), game(70, "Finished", phase="finished"),
        game(71, "Live", 19, control=fixture["time_control"]),
    ]
    games = {g["game_id"]: g for g in games}
    games[61]["clock"]["paused_since"] = NOW - 3600000
    games[61]["players"]["black"].update(username=LONG_NAME, rank=13)
    for number in (61, 62, 71):
        games[number]["players"]["white"]["rank"] = 30
    return games


def snapshot(games):
    return [dict(id=i, width=g["width"], height=g["height"], json=g, **g["players"])
            for i, g in games.items()]


def append(game, move):
    game["moves"].append(move)
    game["clock"].update(current_player=9 if len(game["moves"]) % 2 else 7, last_move=NOW)


async def exercise(client):
    ui = client.ui
    games = roster()
    positions = 0

    async def button(label):
        await ui("button", label=label)

    async def show(text, **checks):
        await ui("inspect", text=text, **checks)

    async def row(index, name, *labels, enabled=True):
        await ui("row", index=index, texts=[name, *labels], enabled=enabled)

    async def event(name, data):
        await client.ws.send(json.dumps([name, data]))

    async def emit(i, name, data):
        await event(f"game/{i}/{name}", data)

    async def account(player, trigger):
        return await client.exchange(trigger, "automatch/list", {}, login=player, fetch=True, ack=False)

    async def refresh(label, data):
        request = await client.exchange(button(label), fetch=True)
        request.set_result(data)

    async def open_game(i):
        game = games[i]
        client.size = game["width"]
        opponent = LONG_WHITE if i == 62 else game["players"]["white"]["username"]
        await ui("inspect", label="Refresh")
        await client.exchange(ui("open", opponent=opponent),
                              "game/connect", dict(game_id=i, chat=False))
        await emit(i, "gamedata", game)

    async def back(i):
        request = await client.exchange(ui("back"), "game/disconnect", dict(game_id=i), ack=False, fetch=True)
        request.set_result(snapshot(games))
        await ui("inspect", label="Refresh", absent=["Play", "Accept score", "Confirm resignation"])

    async def board(i, photo, *, pending=None, uncertain=False, message=None, locked=False):
        nonlocal positions
        game = games[i]
        submitted = pending is not None
        moves = pending if submitted else game["moves"]
        mine = len(moves) % 2 == 0
        turn = "YOUR TURN" if mine else "THEIR TURN"
        if mine and moves[-1] == "..":
            turn += "   /   OPPONENT PASSED"
        header = f"Connected   /   {turn}   /   {len(moves)} moves"
        detail = "FISCHER\n+1d"
        black, white = "2d 14h", "3d 15h"
        timing = "Fischer 3d + 1d (max 7d)"
        if i == 61:
            white = "3d 04h"
        if i == 63:
            black = white = timing = "Untimed"
            detail = ""
        if uncertain:
            black, white = "? " + black, "? " + white
            message = "Action unconfirmed. Waiting for the OGS position; nothing will be resent."
        elif submitted:
            message = "Waiting for OGS…"
        elif not message:
            rating = "Rated" if i == 61 else "Unrated"
            message = f"{rating}  /  Japanese  /  {timing}  /  H0  /  Komi 6.5"
        playable = mine and not submitted and not locked
        controls = {"Back to games": not submitted, "Resign": not submitted, "Play": False,
                    "Pass": playable, "Request undo": not submitted}
        await ui("board", ply=len(moves), last=client.point(moves[-1]), stones=client.position(moves),
                 mine=playable, photo=photo, header=header, message=message, controls=controls,
                 clocks=[[game["players"]["white"]["username"], white, detail],
                         [LONG_BLACK if i == 61 else "Black [17k]", black, detail]],
                 submitted=submitted, uncertain=uncertain,
                 **({"lock": "PLAY LOCKED   /   Paused: System"} if locked else {}))
        positions += 1
        if submitted:
            await ui("pending")  # actually tap disabled Back while the peer withholds the position

    async def score(i, photo):
        game = games[i]
        await ui("score", board=client.position(game["moves"]), stones=game.get("removed", ""), photo=photo,
                 blackTotal="0", whiteTotal="175.5" if i == 62 else "6.5",
                 controls={"Accept score": True, "Reject & resume": True, "Back to games": True},
                 absent=["Play", "Pass"])

    async def submit(i, move, ack=True):
        await client.exchange(ui("move", point=client.point(move)), "game/move", dict(game_id=i, move=move), ack=ack)

    async def broadcast(i, move):
        append(games[i], move)
        await emit(i, "move", dict(move_number=len(games[i]["moves"]), move=move))
        await emit(i, "clock", games[i]["clock"])

    await ui("inspect", label="Sign in with OGS", absent=["Correspondence"])
    request = await account(7, button("Sign in with OGS"))
    request.set_result([])
    await show("Signed in as Black [17k]")
    await button("Correspondence")
    await show("No current correspondence games.", photo="empty")
    await refresh("Refresh", None)
    await ui("inspect", label="Retry", photo="error")
    await refresh("Retry", snapshot(games))
    await show("4 need attention   /   10 total", absent=["Live [1d]", "Finished", "Open", "Resume"])
    await row(0, "Cedar", "Your turn", "Black   ·   9×9   ·   Move 2   ·   Unrated", "2d 13h")
    await row(1, LONG_WHITE, "Needs scoring")
    await row(2, "Maple", "Untimed")
    await row(3, "Aspen", "Paused")
    await row(4, "Birch [1d]", "Waiting", "Black   ·   9×9   ·   Move 3   ·   Rated", "3d 2h")
    await show("Page 1 of 2", controls={"Previous": False, "Next": True}, photo="games")
    await button("Next")
    await row(0, "Ash", "Unsupported board size · Use OGS", enabled=False)
    await row(1, "Alder", "Waiting")
    await show("Page 2 of 2", controls={"Previous": True, "Next": False}, photo="more",
               absent=["Live [1d]", "Finished", "Open", "Resume"])
    await button("Previous")
    await show("Page 1 of 2")
    await refresh("Refresh", None)
    await ui("inspect", label="Retry", photo="stale")
    await row(0, "Cedar", "Your turn")
    await refresh("Retry", snapshot(games))
    await ui("inspect", label="Refresh")
    await button("Back")
    await show("1 to resume", photo="mixed-lobby")
    await button("Play live")
    await row(0, "Live [1d]", "Resume")
    await show("1 to resume", absent=["Cedar", "Find rated game"], photo="live")
    await button("Back")
    await button("Correspondence")

    # Wait for both account events to render *before* returning the older GET.
    request = await client.exchange(button("Refresh"), fetch=True)
    await show("Loading games…", controls={"Refresh": False})
    await event("active_game", dict(id=65, move_number=2, player_to_move=7,
                                    paused_since=NOW - 3600000, white=dict(id=9, rank=29)))
    await event("active_game", dict(id=66, phase="finished"))
    await show("5 need attention   /   9 total", controls={"Refresh": False}, absent=["Elm"])
    request.set_result(snapshot(games))
    await ui("inspect", label="Refresh")
    await show("5 need attention   /   9 total", absent=["Elm"], photo="merged")
    await row(4, "Willow [1k]", "Your turn", "Black   ·   9×9   ·   Move 2   ·   Unrated")
    append(games[65], "ff")
    del games[66]
    # No active_game for Pine: only the reconnect overview can repair this row.
    request = await account(7, client.ws.close())
    append(games[67], "gg")
    request.set_result(snapshot(games))
    await show("6 need attention   /   9 total", photo="reconnected")
    await row(2, "Pine", "Your turn")

    await open_game(60)
    await board(60, "turn")
    await ui("preview", point=40, controls={"Play": True, "Pass": False, "Cancel": True, "Back to games": True})
    await back(60)
    await open_game(61)
    # Old same-size frames, plus an old payload on the current topic. A new
    # authoritative clock on Birch is the processing barrier before inspection.
    for kind, data in [("gamedata", games[60]), ("move", dict(move_number=4, move="ee")),
                       ("clock", games[60]["clock"]), ("phase", "stone removal"), ("error", {})]:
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
    await board(64, "paused", locked=True)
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
        request = await client.exchange(client.ws.close(), "game/connect", dict(game_id=60, chat=False),
                                        login=7, fetch=True)
        await board(60, f"uncertain-{move}", pending=before, uncertain=True)
        request.set_result(snapshot(games))
        await emit(60, "gamedata", games[60])
        note = ("Last move confirmed by OGS." if committed else
                "Last move not confirmed. Check the board before playing.")
        await board(60, f"recovered-{move}", message=note)
        await back(60)
        # The confirmed move puts Cedar last among the waiting games. The
        # opponent's reply later puts it first, and Back preserves the page.
        await button("Next" if committed else "Previous")
        await row(0, "Cedar", "Waiting" if committed else "Your turn",
                  f"Black   ·   9×9   ·   Move {3 if committed else 4}   ·   Unrated")
        await open_game(60)
        await board(60, f"reopened-{move}")
        if committed:
            await broadcast(60, "bb")
            await board(60, "opponent-reply")

    await emit(60, "removed_stones_accepted", dict(phase="finished", winner=7, outcome="Resignation"))
    await show("Black wins · Resignation", controls={"Back to games": True}, photo="daily-result")
    await show("Black [17k]")
    await show("Cedar")
    del games[60]
    await back(60)
    await show("5 need attention   /   8 total", absent=["Cedar", "Elm", "Next"], photo="finished-removed")
    await button("Back")
    await button("Back to main lobby")
    await ui("inspect", label="Sign in with OGS", absent=["Signed in as Black [17k]", "Correspondence"])
    request = await account(9, button("Sign in with OGS"))
    await show("Signed in as White")
    await button("Correspondence")
    await show("Loading games…", absent=["Maple", "Birch", "Open"], controls={"Refresh": False})
    other = games[69]
    other.update(game_id=91, black_player_id=8,
                 players=dict(black=dict(id=8, username="Spruce", ranking=13), white=dict(id=9, username="White")))
    other["clock"].update(game_id=91, black_player_id=8)
    request.set_result(snapshot({91: other}))
    await show("1 need attention   /   1 total", absent=["Maple", "Birch", "Next"], photo="new-account")
    await row(0, "Spruce [17k]", "Your turn", "White   ·   9×9   ·   Move 1   ·   Unrated")
    await button("Back")
    await button("Back to main lobby")
    await ui("inspect", label="Sign in with OGS")
    await ui("quit")
    return dict(positions_checked=positions, overview_gets=client.gets, subscriptions=client.opens,
                moves_received=client.moves, recovery=["confirmed", "not confirmed"])
