# /// script
# requires-python = ">=3.11"
# dependencies = ["websockets==15.0.1"]
# ///
"""Two real Qt processes, a loopback OGS protocol peer and an independent GTP referee."""
import asyncio
import json
import os
import subprocess
import sys
import time
from contextlib import AsyncExitStack, asynccontextmanager
from pathlib import Path


PLAYERS = (7, 9)
LETTERS = "ABCDEFGHJKLMNOPQRST"
BETA = "beta.online-go.com"
GAME = 10399


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def point(vertex, size=19):
    vertex = vertex.upper()
    if vertex == "PASS":
        return -1
    check(len(vertex) >= 2 and vertex[0] in LETTERS[:size] and vertex[1:].isascii()
          and vertex[1:].isdigit(), f"invalid GTP vertex: {vertex}")
    return from_xy(LETTERS.index(vertex[0]), size - int(vertex[1:]), size)


def from_xy(x, y, size=19):
    if x == y == -1:
        return -1
    check(0 <= x < size and 0 <= y < size, f"coordinate ({x}, {y}) outside {size}×{size} board")
    return y * size + x


def xy(index, size=19):
    if index == -1:
        return [-1, -1]
    check(0 <= index < size * size, f"intersection {index} outside {size}×{size} board")
    return [index % size, index // size]


def gtp_vertex(index, size=19):
    x, y = xy(index, size)
    return "PASS" if index == -1 else f"{LETTERS[x]}{size - y}"


def encode(index, size=19):
    return ".." if index == -1 else "".join(chr(97 + n) for n in xy(index, size))


def decode(move, size=19):
    if move == "..":
        return -1
    check(len(move) == 2 and move.isascii() and move.islower() and move.isalpha(),
          f"invalid OGS coordinate: {move}")
    x, y = (ord(c) - ord("a") for c in move)
    return from_xy(x, y, size)


async def beta_record():
    from websockets.asyncio.client import connect

    # The only external connection is anonymous, read-only and closed before
    # the first UI action. Never forward client frames to beta or production.
    data = subprocess.check_output([
        "curl", "-q", "--fail", "--silent", "--show-error", "--max-time", "10",
        f"https://{BETA}/api/v1/games/{GAME}",
    ])
    record = json.loads(data)["gamedata"]
    async with asyncio.timeout(15), connect(f"wss://{BETA}/", close_timeout=2) as ws:
        await ws.send(json.dumps(["authenticate", {"jwt": "", "client": "Goban"}, 1]))
        await ws.send(json.dumps(["game/connect", {"game_id": GAME, "chat": False}, 2]))
        while True:
            frame = json.loads(await ws.recv())
            if frame[0] == f"game/{GAME}/gamedata":
                break
        for key in ("moves", "winner", "score", "outcome", "phase", "removed", "rules", "komi"):
            check(frame[1][key] == record[key], f"beta REST/WebSocket mismatch: {key}")
    check(record["phase"] == "finished" and record["rules"] == "chinese"
          and record["width"] == record["height"] == 19 and not record["handicap"]
          and record["initial_state"] == {"black": "", "white": ""}
          and record["komi"] == 7.5 and record["outcome"] == "29.5 points"
          and record["winner"] == record["players"]["white"]["id"], "unexpected beta record")
    print(f"OGS beta #{GAME}: guest REST and WebSocket agree; replaying {len(record['moves'])} moves locally")
    return record


@asynccontextmanager
async def process(*args, **env):
    child = await asyncio.create_subprocess_exec(
        *args, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
        env={**os.environ, **env})
    try:
        yield child
    finally:
        child.stdin.close()
        try:
            await asyncio.wait_for(child.wait(), 6)
        except TimeoutError:
            child.kill()
            await child.wait()
            raise
    check(child.returncode == 0, f"{args[0]} exit {child.returncode}")


class Referee:
    def __init__(self, child, size=19):
        check(size in (9, 13, 19), f"unsupported board size: {size}")
        self.child = child
        self.size = size

    async def setup(self):
        await self.gtp(f"boardsize {self.size}")
        await self.gtp("clear_board")
        await self.gtp("komi 7.5")

    async def gtp(self, command):
        self.child.stdin.write((command + "\n").encode())
        reply = (await self.child.stdout.readuntil(b"\n\n")).decode().strip()
        check(reply.startswith("="), f"GNU Go rejected {command}: {reply}")
        return reply[1:].strip()

    async def stones(self):
        cells = ["0"] * (self.size * self.size)
        for n, color in enumerate(("black", "white"), 1):
            for move in (await self.gtp(f"list_stones {color}")).split():
                cells[point(move, self.size)] = str(n)
        return "".join(cells)

    async def final_count(self, cells, dead):
        # GNU Go settles open borders internally for final_score. Its GTP
        # territory lists contain only points empty on the original board.
        check(len(cells) == self.size * self.size, "wrong referee board length")
        removed = {point(v, self.size) for v in dead}
        rows = {}
        for color, side, komi in [("1", "black", 0), ("2", "white", 7.5)]:
            vertices = await self.gtp(f"final_status_list {side}_territory")
            occupied = {i for i, stone in enumerate(cells) if stone == color}
            territory = {point(v, self.size) for v in vertices.split()} | (removed - occupied)
            living = occupied - removed
            area = living | territory
            rows[side] = dict(territory=len(territory), stones=len(living), komi=komi,
                              total=len(area) + komi,
                              scoring_positions="".join(encode(i, self.size) for i in sorted(area)))
        return rows


class Client:
    def __init__(self, child, size=19):
        check(size in (9, 13, 19), f"unsupported board size: {size}")
        self.child = child
        self.size = size
        self.commands = asyncio.Queue()
        self.ws = None

    async def ui(self, action, **fields):
        self.child.stdin.write((json.dumps(dict(action=action, size=self.size, **fields)) + "\n").encode())
        if action != "quit":
            reply = await asyncio.wait_for(self.child.stdout.readline(), 9)
            check(reply == b"ok\n", f"Qt failed {action}: {reply!r}")

    async def emit(self, kind, data):
        await self.ws.send(json.dumps([f"game/42/{kind}", data]))

    async def expect(self, name, payload, ack=True):
        frame = await asyncio.wait_for(self.commands.get(), 5)
        check(frame[:2] == [name, payload], f"expected {name} {payload}, got {frame}")
        if ack:
            await self.ws.send(json.dumps([frame[2], None]))


async def play(clients, engine, record, directory):
    async def both(*tasks):
        return await asyncio.gather(*tasks)

    async def broadcast(kind, data):
        await both(*(c.emit(kind, data) for c in clients.values()))

    fixture = json.loads(Path("tests/fixtures/game.json").read_text())
    history = []
    fixture.update(rules="chinese", komi=7.5, moves=history, allow_superko=False,
                   superko_algorithm="csk", allow_self_capture=False, allow_ko=False)
    for color in ("black", "white"):
        fixture["players"][color]["username"] = color.title()
    clock = fixture["clock"]
    clock["black_time"]["thinking_time"] = 1200
    clock["white_time"]["thinking_time"] = 900
    clock["last_move"] = time.time_ns() // 1_000_000

    async def sync(client):
        await client.expect("game/connect", {"game_id": 42, "chat": False})
        await client.emit("gamedata", fixture)

    positions = 0

    async def board(ply, last, stones, photo=None):
        nonlocal positions
        await both(*(c.ui("board", ply=ply, mine=player == PLAYERS[ply % 2], last=last, stones=stones,
                          **({"photo": photo} if photo else {})) for player, c in clients.items()))
        positions += len(clients)

    async def undo(player, response, count=1):
        number = len(history)
        payload = {"game_id": 42, "move_number": number}
        requester = clients[player]
        opponent = clients[9 if player == 7 else 7]
        await requester.ui("button", label="Request undo")
        await requester.expect("game/undo/request", payload)
        await broadcast("undo_requested", {"move_number": number, "requested_by": player,
                                           "undo_move_count": count})
        await both(requester.ui("undo", mine=True, count=count),
                   opponent.ui("undo", mine=False, count=count))
        actor = requester if response == "Withdraw request" else opponent
        await actor.ui("button", label=response)
        if response == "Accept undo":
            await actor.expect("game/undo/accept", payload)
            await broadcast("undo_accepted", {"move_number": number, "undo_move_count": count})
        else:
            await actor.expect("game/undo/cancel", payload)
            await broadcast("undo_canceled", number)

    async def submit(color, vertex, drop=False):
        ply = len(history)
        mover = clients[PLAYERS[ply % 2]]
        index = point(vertex)
        await mover.ui("move", point=index)
        await mover.expect("game/move", {"game_id": 42, "move": encode(index)}, ack=not drop)
        await engine.gtp(f"play {color} {vertex}")
        history.append(xy(index))
        now = time.time_ns() // 1_000_000
        clock[color + "_time"]["thinking_time"] -= (now - clock["last_move"]) / 1000
        clock.update(current_player=PLAYERS[1 - ply % 2], last_move=now)
        for client in clients.values():
            if drop and client is mover:
                await client.ws.close()
                await sync(client)
            else:
                await client.emit("move", {"move_number": ply + 1, "move": xy(index)})
                await client.emit("clock", clock)
        return await engine.stones()

    await engine.setup()
    await both(*(c.ui("join") for c in clients.values()))
    await both(*(sync(c) for c in clients.values()))
    last, passes, captures = -1, 0, 0
    stones = "0" * 361
    undone = None
    with (directory / "moves.jsonl").open("w") as log:
        for ply in range(600):
            who = PLAYERS[ply % 2]
            photo = {0: "opening", 5: "recovered", 30: "play"}.get(ply)
            await board(ply, last, stones, photo)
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
                vertex = gtp_vertex(from_xy(x, y))
            else:
                vertex = await engine.gtp(f"reg_genmove {color}")
            index = point(vertex)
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
            log.write(json.dumps({"ply": ply + 1, "color": color, "move": vertex, "captures": captures}) + "\n")
            log.flush()
            passes = passes + 1 if index == -1 else 0
            if passes == 2:
                break
        check(passes == 2, "no natural double pass in 600 moves")
        check(undone is not None, "no accepted undo")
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
        removed = "".join(sorted(encode(point(v)) for v in dead))
        rows = await engine.final_count(stones, dead)
        margin = rows["black"]["total"] - rows["white"]["total"]
        check(margin == float(score[2:]) * (1 if winner == 7 else -1),
              "GNU Go territory does not account for the final margin")
    await broadcast("phase", "stone removal")
    await broadcast("removed_stones", {"all_removed": removed})
    for player, client in clients.items():
        await client.ui("accept", stones=removed, board=stones, both=not record)
        await client.expect("game/removed_stones/accept", {"game_id": 42, "stones": removed,
                                                         "strict_seki_mode": False})
        await broadcast("removed_stones_accepted", {"player_id": player, "stones": removed})
    expected = {}
    final = {"phase": "finished", "winner": winner, "outcome": outcome, "score": rows}
    result = ("Black" if winner == 7 else "White") + " wins · " + outcome
    for side, row in rows.items():
        # A score of zero territory permits no squares on empty intersections.
        expected[side] = row["scoring_positions"] if row["territory"] else ""
        expected[side + "Total"] = f'{row["total"]:g}'
    await broadcast("removed_stones_accepted", final)
    for c in clients.values():
        await c.ui("finish", result=result, board=stones, stones=removed, both=not record, **expected)
        await c.expect("game/disconnect", {"game_id": 42}, ack=False)
        await c.ui("quit")
    await engine.gtp("quit")
    return dict(moves=len(history), captures=captures, result=result,
                positions_checked=positions, undone_and_replayed=undone)


async def main(mode):
    from websockets.asyncio.server import serve

    check(mode in ("acceptance", "acceptance-beta"), "unknown test mode")
    directory = Path("dist") / mode
    directory.mkdir(parents=True, exist_ok=True)
    report = directory / "result.json"
    report.unlink(missing_ok=True)
    record = await beta_record() if mode == "acceptance-beta" else None
    clients = {}
    closed = []

    async def peer(ws):
        player = int(ws.request.path[1:])
        client = clients[player]
        client.ws = ws
        auth = json.loads(await ws.recv())
        check(auth[0] == "authenticate" and auth[1]["jwt"] == "loopback", "unexpected authentication")
        await ws.send(json.dumps([auth[2], {"id": player, "username": "Black" if player == 7 else "White"}]))
        await ws.send(json.dumps(["active_game", {"id": 42, "width": 19, "height": 19, "phase": "play"}]))
        async for message in ws:
            frame = json.loads(message)
            if frame[0] == "net/ping":
                await ws.send(json.dumps(["net/pong", {"client": frame[1]["client"],
                                                       "server": time.time_ns() // 1_000_000}]))
            elif frame[0] not in ("automatch/list", "game/latency"):
                client.commands.put_nowait(frame)
        closed.append(player)

    async with serve(peer, "127.0.0.1", 0, close_timeout=1) as server, AsyncExitStack() as stack:
        engine = Referee(await stack.enter_async_context(process(
            "gnugo", "--mode", "gtp", "--level", "0", "--never-resign", "--chinese-rules", "-r", "23")))
        for player in PLAYERS:
            clients[player] = Client(await stack.enter_async_context(process(
                ".work/host/goban-host", "acceptance", ".work/acceptance",
                GOBAN_TEST_DIR=str(directory), GOBAN_TEST_PLAYER=str(player), GOBAN_PAIRING="0",
                GOBAN_TEST_PORT=str(server.sockets[0].getsockname()[1]))))
        async with asyncio.timeout(120):
            result = await play(clients, engine, record, directory)
    check(sorted(closed) == [7, 7, 9], f"incomplete WebSocket handshakes: {closed}")
    for c in clients.values():
        check(c.commands.empty(), "unexpected additional client command")
    result["source"] = f"beta #{GAME} replay" if record else "GNU Go self-play"
    report.write_text(json.dumps(result, indent=2) + "\n")
    print(f"PASS {result} — {directory}")


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1]))
