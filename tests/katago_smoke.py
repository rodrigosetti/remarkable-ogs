"""Check the remote KataGo launcher without a Qt host or GNU Go."""

import asyncio
import json
import os
import re
import subprocess
import sys

from acceptance import check
from remote import LOOPBACK, Model, launcher


async def main() -> None:
    refused = await asyncio.to_thread(
        subprocess.run,
        [sys.executable, "scripts/katago.py"],
        capture_output=True,
        text=True,
        timeout=5,
        env=dict(os.environ, KATAGO_HOST="192.168.1.1", KATAGO_ACCEPTANCE="1"),
    )
    check(
        refused.returncode != 0 and "acceptance requires loopback" in refused.stderr,
        f"non-loopback acceptance was not refused: {refused}",
    )

    async with launcher() as port:
        reader, writer = await asyncio.open_connection(LOOPBACK, port)
        try:

            async def gtp(command: str) -> str:
                writer.write((command + "\n").encode())
                reply = await asyncio.wait_for(reader.readuntil(b"\n\n"), 20)
                check(reply.startswith(b"="), f"{command}: {reply!r}")
                return reply[1:].decode().strip()

            models: list[Model] = json.loads(await gtp("kata-get-models"))
            check(
                [model["usesHumanSLProfile"] for model in models] == [False, True],
                f"expected regular and HumanSL models: {models}",
            )
            for param in ("maxVisits", "maxVisitsPondering", "numSearchThreads"):
                check(await gtp(f"kata-get-param {param}") == "1", f"{param} is not 1")

            ranks = [f"{rank}k" for rank in range(20, 0, -1)] + [
                f"{rank}d" for rank in range(1, 10)
            ]
            profiles = [f"{prefix}_{rank}" for prefix in ("rank", "preaz") for rank in ranks] + [
                f"proyear_{year}" for year in range(1800, 2024)
            ]
            for profile in profiles:
                await gtp(f"kata-set-param humanSLProfile {profile}")
                check(await gtp("kata-get-param humanSLProfile") == profile, f"expected {profile}")

            await gtp("kata-set-param allowResignation false")
            for size, profile in (
                (9, None),
                (9, "rank_20k"),
                (13, "preaz_9d"),
                (19, "proyear_1800"),
            ):
                await gtp(f"boardsize {size}")
                await gtp("clear_board")
                if profile:
                    await gtp(f"kata-set-param humanSLProfile {profile}")
                await gtp(f"kata-set-param humanSLChosenMoveProp {int(bool(profile))}")
                move = await gtp("genmove b")
                check(re.fullmatch(r"[A-HJ-T](?:[1-9]|1[0-9])", move), f"invalid opening: {move}")
                await gtp("undo")
                await gtp(f"play b {move}")
        finally:
            writer.close()
            await writer.wait_closed()
    print(
        f"PASS both models, {len(profiles)} HumanSL profiles, four legal openings, and loopback guard"
    )


if __name__ == "__main__":
    asyncio.run(main())
