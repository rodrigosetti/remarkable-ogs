"""Serve one local KataGo game at a time over GTP."""

from __future__ import annotations

import argparse
import hashlib
import ipaddress
import os
import platform
import re
import shutil
import socket
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

WORK = Path(__file__).resolve().parents[1] / ".work" / "katago"
RELEASES = "https://github.com/lightvector/KataGo/releases/download"
HUMAN = "b18c384nbt-humanv0.bin.gz"
HUMAN_SHA256 = "637746e44f0efe00ad1245a50aa9bbf0716efe364c43965ead97bd6835d84ab5"
VERSION = "v1.19.0"
EIGEN = f"katago-{VERSION}-eigen-linux-x64"
EIGEN_SHA256 = "1331e745240542a830fedcb41e84380c3cbb62a777baac7cae18c3f1e3ebf3e9"
# SquashFS offset within the pinned AppImage. Extract the ELF once; FUSE
# is not available on every CI runner. Ubuntu supplies the linked libraries.
EIGEN_APPIMAGE_OFFSET = "944632"
EIGEN_FILES = {
    "katago": "b7642abfa83586e9f90e88ea3004983e1e1387a59d3f96c15dd4c16e57533e23",
    "default_gtp.cfg": "255f7c2870bedc710a682a5a265382310f25e69d908eb3403446e4bd0feaee54",
}
REGULAR = "g170e-b10c128-s1141046784-d204142634.bin.gz"
REGULAR_SHA256 = "1a8e05a4ea3fca20dab79410cbb566c760767fcdd2fa0b701cfe259a84cc8b04"
LAN = [ipaddress.ip_network(net) for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")]

# Only synchronous game commands. In particular, loadsgf and printsgf can
# access arbitrary files on the Mac and must not be exposed to the network.
GAME_COMMANDS = set(
    b"""
    protocol_version name version known_command list_commands quit
    boardsize clear_board komi get_komi fixed_handicap place_free_handicap set_free_handicap
    play genmove undo final_score final_status_list showboard time_settings time_left
    kata-time_settings kata-list_time_settings kata-get-rules kata-set-rules kata-set-rule
    kata-get-models kata-list-params kata-get-param kata-set-param kata-get-params kata-set-params
""".split()
)


def endpoint() -> tuple[str, int]:
    host = os.getenv("KATAGO_HOST")
    if not host and sys.platform == "linux":
        host = "127.0.0.1"
    if not host:
        route = subprocess.run(["route", "-n", "get", "default"], capture_output=True, text=True)
        match = re.search(r"interface: (\S+)", route.stdout)
        if match:
            host = subprocess.run(
                ["ipconfig", "getifaddr", match[1]], capture_output=True, text=True
            ).stdout.strip()
    if not host:
        sys.exit(
            "No LAN address found. Connect to Wi-Fi or set KATAGO_HOST to the Mac's LAN IPv4 address."
        )
    address = ipaddress.IPv4Address(host)
    if not (address.is_loopback or any(address in network for network in LAN)):
        sys.exit("Set KATAGO_HOST to a private LAN IPv4 address, not a public or wildcard address.")
    port = int(os.getenv("KATAGO_PORT", "19190"))
    if not 1 <= port <= 65535:
        sys.exit("KATAGO_PORT must be between 1 and 65535.")
    return str(address), port


def verify(path: Path, sha256: str) -> None:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != sha256:
        raise RuntimeError(f"{path}: SHA-256 mismatch.")


def download(path: Path, url: str, sha256: str) -> None:
    print(f"Downloading {path.name}...", flush=True)
    subprocess.run(["curl", "-q", "-fSL", "--proto", "=https", "-o", path, url], check=True)
    verify(path, sha256)


def cached_download(path: Path, url: str, sha256: str) -> Path:
    if path.exists():
        verify(path, sha256)
    else:
        with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
            staged = Path(tmp) / path.name
            download(staged, url, sha256)
            staged.replace(path)
    return path


def linux_assets() -> tuple[Path, Path, Path]:
    if platform.machine() != "x86_64":
        sys.exit("The pinned Linux CPU KataGo setup requires x86-64.")
    directory = WORK / EIGEN
    directory.mkdir(exist_ok=True)
    missing: list[str] = []
    for name, sha256 in EIGEN_FILES.items():
        path = directory / name
        if path.exists():
            verify(path, sha256)
        else:
            missing.append(name)
    if missing:
        with tempfile.TemporaryDirectory(dir=directory) as tmp:
            archive = Path(tmp) / f"{EIGEN}.zip"
            download(archive, f"{RELEASES}/{VERSION}/{archive.name}", EIGEN_SHA256)
            with ZipFile(archive) as bundle:
                for name in missing:
                    member = Path(bundle.extract(name, tmp))
                    if name == "katago":
                        native = Path(tmp) / "katago-native"
                        with native.open("wb") as output:
                            subprocess.run(
                                [
                                    "unsquashfs",
                                    "-offset",
                                    EIGEN_APPIMAGE_OFFSET,
                                    "-cat",
                                    member,
                                    "usr/bin/katago",
                                ],
                                stdout=output,
                                check=True,
                            )
                        native.chmod(0o755)
                        member = native
                    verify(member, EIGEN_FILES[name])
                    member.replace(directory / name)
    model = cached_download(
        directory / REGULAR, f"https://katagoarchive.org/g170/neuralnets/{REGULAR}", REGULAR_SHA256
    )
    return directory / "katago", model, directory / "default_gtp.cfg"


def mac_assets() -> tuple[str, Path, Path]:
    executable = shutil.which("katago")
    if not executable:
        sys.exit("Install KataGo first: brew install katago")
    share = Path(executable).resolve().parents[1] / "share" / "katago"
    model = max(share.glob("kata1-*.bin.gz"), default=None)
    if not model:
        sys.exit(f"No Homebrew KataGo model in {share}. Try brew reinstall katago.")
    return executable, model, share / "configs" / "gtp_example.cfg"


def engine_command(acceptance: bool) -> list[str | Path]:
    executable, model, config = linux_assets() if sys.platform == "linux" else mac_assets()
    human = cached_download(WORK / HUMAN, f"{RELEASES}/v1.15.0/{HUMAN}", HUMAN_SHA256)
    settings = (
        "rules=aga,maxTime=5,ponderingEnabled=true,delayMoveScale=0,"
        "humanSLProfile=rank_5k,humanSLChosenMoveProp=0,humanSLChosenMoveIgnorePass=true"
    )
    if acceptance:
        settings += (
            ",maxVisits=1,maxVisitsPondering=1,numSearchThreads=1"
            ",nnRandSeed=goban,searchRandSeed=goban"
        )
    return [
        executable,
        "gtp",
        "-model",
        model,
        "-human-model",
        human,
        "-config",
        config,
        "-override-config",
        settings,
    ]


def request(engine: subprocess.Popen[bytes], command: bytes) -> bytes:
    assert engine.stdin is not None and engine.stdout is not None
    engine.stdin.write(command + b"\n")
    engine.stdin.flush()
    lines: list[bytes] = []
    while True:
        line = engine.stdout.readline()
        if not line:
            raise RuntimeError("KataGo stopped before answering. Check its startup messages above.")
        if line == b"\n":
            return b"".join(lines).rstrip()
        lines.append(line)


def play(client: socket.socket, engine: subprocess.Popen[bytes], commands: set[bytes]) -> None:
    with client.makefile("rb") as stream:
        while line := stream.readline(8192):
            if not line.endswith(b"\n"):
                return
            line = line.partition(b"#")[0].strip()
            if not line:
                continue
            match = re.fullmatch(rb"(\d*)[ \t]*([a-zA-Z_-]+)(?:[ \t]+([ -~]*))?", line)
            if not match:
                client.sendall(b"? invalid command\n\n")
                continue
            ident, command, args = match.groups(b"")
            if command not in commands:
                reply = b"? unknown command"
            elif command == b"list_commands":
                reply = b"= " + b"\n".join(sorted(commands))
            elif command == b"known_command":
                reply = b"= true" if args in commands else b"= false"
            else:
                reply = request(engine, command + b" " + args)
            client.sendall(reply[:1] + ident + reply[1:] + b"\n\n")
            if command == b"quit":
                return


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--setup", action="store_true", help="prepare the engine and models without listening"
    )
    setup = parser.parse_args().setup
    acceptance = os.getenv("KATAGO_ACCEPTANCE") == "1"
    if acceptance and os.getenv("KATAGO_HOST") != "127.0.0.1":
        sys.exit("KataGo acceptance requires loopback.")
    address = None if setup else endpoint()
    WORK.mkdir(parents=True, exist_ok=True)
    args = engine_command(acceptance)
    if address is None:
        print(f"KataGo assets ready in {WORK}")
        return
    host, port = address
    with socket.create_server(address, backlog=1) as server:
        while True:
            with subprocess.Popen(
                args, cwd=WORK, stdin=subprocess.PIPE, stdout=subprocess.PIPE
            ) as engine:
                try:
                    capabilities = request(engine, b"list_commands")
                    if not capabilities.startswith(b"="):
                        raise RuntimeError("KataGo did not report its GTP commands.")
                    commands = GAME_COMMANDS.intersection(capabilities[1:].split())
                    print(
                        f"KataGo ready — enter {host}:{port} on the device (GTP).\n"
                        "Trusted LAN only; no authentication. Press Ctrl-C to stop.",
                        flush=True,
                    )
                    client, peer = server.accept()
                    with client:
                        print(f"Connected: {peer[0]}", flush=True)
                        try:
                            play(client, engine, commands)
                        except ConnectionError:
                            pass  # A dropped Wi-Fi connection ends this game.
                finally:
                    engine.terminate()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(f"KataGo: {error}")
