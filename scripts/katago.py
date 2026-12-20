"""Serve one local KataGo game at a time over GTP on a trusted Mac LAN."""
import hashlib
import ipaddress
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile


WORK = Path(__file__).resolve().parents[1] / ".work" / "katago"
HUMAN = "b18c384nbt-humanv0.bin.gz"
SHA256 = "637746e44f0efe00ad1245a50aa9bbf0716efe364c43965ead97bd6835d84ab5"
LAN = [ipaddress.ip_network(net) for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")]

# Only synchronous game commands. In particular, loadsgf and printsgf can
# access arbitrary files on the Mac and must not be exposed to the network.
GAME_COMMANDS = set(b"""
    protocol_version name version known_command list_commands quit
    boardsize clear_board komi get_komi fixed_handicap place_free_handicap set_free_handicap
    play genmove undo final_score final_status_list showboard time_settings time_left
    kata-time_settings kata-list_time_settings kata-get-rules kata-set-rules kata-set-rule
    kata-get-models kata-list-params kata-get-param kata-set-param kata-get-params kata-set-params
""".split())


def endpoint():
    host = os.getenv("KATAGO_HOST")
    if not host:
        route = subprocess.run(["route", "-n", "get", "default"], capture_output=True, text=True)
        match = re.search(r"interface: (\S+)", route.stdout)
        if match:
            host = subprocess.run(["ipconfig", "getifaddr", match[1]], capture_output=True, text=True).stdout.strip()
    if not host:
        sys.exit("No LAN address found. Connect to Wi-Fi or set KATAGO_HOST to the Mac's LAN IPv4 address.")
    address = ipaddress.IPv4Address(host)
    if not (address.is_loopback or any(address in network for network in LAN)):
        sys.exit("Set KATAGO_HOST to a private LAN IPv4 address, not a public or wildcard address.")
    port = int(os.getenv("KATAGO_PORT", "19190"))
    if not 1 <= port <= 65535:
        sys.exit("KATAGO_PORT must be between 1 and 65535.")
    return str(address), port


def human_model():
    model = WORK / HUMAN
    if model.exists():
        return model
    print("Downloading KataGo's HumanSL model (97 MiB)...", flush=True)
    with tempfile.TemporaryDirectory(dir=WORK) as tmp:
        download = Path(tmp) / HUMAN
        subprocess.run(["curl", "-q", "-fSL", "--proto", "=https", "-o", download,
                        f"https://github.com/lightvector/KataGo/releases/download/v1.15.0/{HUMAN}"], check=True)
        digest = hashlib.sha256()
        with download.open("rb") as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != SHA256:
            sys.exit("HumanSL model checksum mismatch; download discarded.")
        download.replace(model)
    return model


def engine_command():
    executable = shutil.which("katago")
    if not executable:
        sys.exit("Install KataGo first: brew install katago")
    share = Path(executable).resolve().parents[1] / "share" / "katago"
    model = max(share.glob("kata1-*.bin.gz"), default=None)
    if not model:
        sys.exit(f"No Homebrew KataGo model in {share}. Try brew reinstall katago.")
    args = [executable, "gtp", "-model", model]
    settings = "rules=chinese-ogs,maxTime=2,ponderingEnabled=false"
    if os.getenv("KATAGO_ACCEPTANCE") == "1":
        if os.getenv("KATAGO_HOST") != "127.0.0.1":
            sys.exit("KataGo acceptance requires loopback.")
        settings += (",maxVisits=1,allowResignation=false,numSearchThreads=1"
                     ",nnRandSeed=goban,searchRandSeed=goban")
    rank = os.getenv("RANK")
    if rank:
        if not re.fullmatch(r"(?:[1-9]|1[0-9]|20)k|[1-9]d", rank):
            sys.exit("Use RANK=20k through 1k or 1d through 9d.")
        args.extend(["-human-model", human_model()])
        settings += f",humanSLProfile=rank_{rank},delayMoveScale=0"
    config = "gtp_human5k_example.cfg" if rank else "gtp_example.cfg"
    return args + ["-config", share / "configs" / config, "-override-config", settings]


def request(engine, command):
    engine.stdin.write(command + b"\n")
    engine.stdin.flush()
    lines = []
    while True:
        line = engine.stdout.readline()
        if not line:
            raise RuntimeError("KataGo stopped before answering. Check its startup messages above.")
        if line == b"\n":
            return b"".join(lines).rstrip()
        lines.append(line)


def play(client, engine, commands):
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


def main():
    host, port = endpoint()
    WORK.mkdir(parents=True, exist_ok=True)
    args = engine_command()
    with socket.create_server((host, port), backlog=1) as server:
        while True:
            with subprocess.Popen(args, cwd=WORK, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as engine:
                try:
                    capabilities = request(engine, b"list_commands")
                    if not capabilities.startswith(b"="):
                        raise RuntimeError("KataGo did not report its GTP commands.")
                    commands = GAME_COMMANDS.intersection(capabilities[1:].split())
                    print(f"KataGo ready — enter {host}:{port} on the device (GTP).\n"
                          "Trusted LAN only; no authentication. Press Ctrl-C to stop.", flush=True)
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
