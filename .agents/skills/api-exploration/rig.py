"""A server of its own for a walk: booted on a card that is not there, spoken
to over TCP, with a home, a data folder and a ceiling of memory of its own.

    with Server(folder) as s:
        replies = s.ask("/group_new", 1000, 0, 0)   # what came back, up to a barrier
        tree = s.tree()

Everything it writes is under target/explore/api/ (git-ignored). It makes no
sound: the card is app-exploration's null one, and the session's audio server
is out of its reach.
"""
import os
import resource
import select
import socket
import struct
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
APP = HERE.parent / "app-exploration"
WORK = REPO / "target/explore"
API = WORK / "api"
#: What one server may take of the machine's memory: a command that asks for
#: more ends the server, which is a finding, and not the reader's desktop.
MEMORY = 6 << 30

os.environ.setdefault("CLAUSTERS_FFI_LIB", str(WORK / "build-ffi/debug/libclausters_ffi.so"))
sys.path.insert(0, str(REPO / "clients/python"))
from clausters.base._osclib import Float64, Int64, decode, message  # noqa: E402

__all__ = ["API", "Dead", "Float64", "HERE", "Int64", "REPO", "Server", "WORK", "decode",
           "environment", "message", "read_tree"]


class Dead(Exception):
    """The server stopped answering."""


def environment(folder: Path) -> dict:
    home = folder / "home"
    home.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("CLAUSTERS_", "PIPEWIRE_", "PULSE_", "XDG_"))}
    return env | {
        "HOME": str(home), "XDG_CONFIG_HOME": str(home / "config"),
        "XDG_DATA_HOME": str(home / "data"), "XDG_CACHE_HOME": str(home / "cache"),
        "XDG_STATE_HOME": str(home / "state"), "XDG_RUNTIME_DIR": str(home),
        "TMPDIR": str(home), "RUST_BACKTRACE": "1",
        "ALSA_CONFIG_PATH": str(APP / "null-alsa.conf")}


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Server:
    """`flags` go after the session's own (a flag given twice is refused, so
    one of `OWN` named in `flags` replaces it); `carrier` is "tcp" or "udp"."""
    OWN = {"--host": ["alsa"], "--outputs": ["2"], "--workers": ["2"], "--no-project": []}

    def __init__(self, folder: Path, binary: str = "server", flags=(), carrier: str = "tcp"):
        self.folder = Path(folder)
        self.folder.mkdir(parents=True, exist_ok=True)
        self.port = free_port()
        self.log = self.folder / "server.log"
        self.binary = WORK / "bin" / binary
        env = environment(self.folder) | {"LD_PRELOAD": str(WORK / "pace.so")}
        flags = [str(f) for f in flags]
        own = {**self.OWN, "--port": [str(self.port)]}
        if "--no-persist" not in flags:
            own["--data-dir"] = [str(self.folder / "data")]
        line = [x for flag, value in own.items() if flag not in flags and value is not None
                for x in (flag, *value)]
        with open(self.log, "w") as log:
            self.process = subprocess.Popen(
                [str(self.binary), *line, *flags],
                cwd=self.folder, env=env, stdout=log, stderr=log,
                preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_AS, (MEMORY, MEMORY)))
        self.held = b""
        self.barrier = 1 << 20
        #: Every message nothing asked for, in order: node notifications.
        self.pushed: list = []
        self.sock = None
        self.udp = carrier == "udp"
        end = time.time() + 15
        if self.udp:
            self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            self.sock.connect(("127.0.0.1", self.port))
            while True:
                try:
                    self.sync(0.2)
                    return
                except (Dead, OSError):
                    if self.process.poll() is not None or time.time() > end:
                        raise Dead(f"did not boot: {self.tail()}") from None
        while True:
            try:
                self.sock = socket.create_connection(("127.0.0.1", self.port), 1.0)
                break
            except OSError:
                if self.process.poll() is not None or time.time() > end:
                    raise Dead(f"did not boot: {self.tail()}") from None
                time.sleep(0.05)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()

    def stop(self) -> None:
        if self.sock:
            self.sock.close()
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()

    def tail(self, lines: int = 12) -> str:
        """The last lines of the log, a panic's first line before them."""
        text = self.log.read_text(errors="replace").splitlines()
        panics = [i for i, line in enumerate(text) if "panicked at" in line]
        return "\n".join(text[panics[0]:panics[0] + 3] if panics else text[-lines:])

    def panicked(self) -> str:
        return self.tail(3) if "panicked at" in self.log.read_text(errors="replace") else ""

    # -- the wire

    def raw(self, packet: bytes) -> None:
        try:
            self.sock.sendall(packet if self.udp else struct.pack(">I", len(packet)) + packet)
        except OSError as e:
            raise Dead(f"{e}: {self.tail()}") from None

    def send(self, addr: str, *args) -> None:
        self.raw(message(addr, *args))

    def receive(self, timeout: float):
        """The next message as (address, arguments), or None."""
        end = time.time() + timeout
        while True:
            if len(self.held) >= 4:
                size = struct.unpack(">I", self.held[:4])[0]
                if len(self.held) >= 4 + size:
                    packet, self.held = self.held[4:4 + size], self.held[4 + size:]
                    got = decode(packet)
                    return got[0], list(got[1])
            left = end - time.time()
            if left <= 0 or not select.select([self.sock], [], [], left)[0]:
                return None
            try:
                more = self.sock.recv(1 << 20)
            except OSError:
                more = b""
            if not more:
                raise Dead(f"closed the connection: {self.tail()}")
            self.held += struct.pack(">I", len(more)) + more if self.udp else more

    def sync(self, timeout: float = 20.0) -> list:
        """What came back until everything sent so far was done."""
        self.barrier += 1
        self.send("/server_sync", self.barrier)
        out, end = [], time.time() + timeout
        while True:
            got = self.receive(max(0.0, end - time.time()))
            if got is None:
                raise Dead(f"no answer in {timeout:.0f} s: {self.tail()}")
            if got == ("/server_sync.reply", [self.barrier]):
                return out
            late = got[0] == "/fail" and len(got[1]) == 3  # the engine's own refusal of a node
            if late or got[0] in ("/node_start", "/node_end", "/node_fault", "/node_trigger"):
                self.pushed.append(got)
            else:
                out.append(got)

    def ask(self, addr: str, *args) -> list:
        self.send(addr, *args)
        return self.sync()

    def one(self, addr: str, *args) -> list:
        """The arguments of the one reply a query has."""
        for got in self.ask(addr, *args):
            if got[0] == addr + ".reply":
                return got[1]
        raise Dead(f"{addr} was not answered: {self.tail()}")

    # -- what the server holds

    def clock(self) -> int:
        return int(self.one("/clock_query")[0])

    def settle(self, blocks: int = 40) -> list:
        """Lets the engine run what it was given and its notices come back."""
        out, start = [], self.clock()
        end = time.time() + 10
        while self.clock() < start + 64 * blocks:
            if time.time() > end:
                raise Dead(f"the sample clock stands still: {self.tail()}")
            time.sleep(0.003)
        time.sleep(0.012)  # the serving loop's tick, which hands the notices on
        out += self.sync()
        return out

    def tree(self) -> dict:
        return read_tree(self.one("/group_queryTree", 0, 2))


def read_tree(args: list) -> dict:
    """`/group_queryTree.reply` at detail 2, as nested nodes: a group has
    `children`, a synth `controls` (in order), `maps`, `reads`, `writes`."""
    at = 1

    def take(n=1):
        nonlocal at
        got = args[at:at + n]
        at += n
        return got if n > 1 else got[0]

    def node() -> dict:
        ident, count, name = take(3)
        if count < 0:
            controls = [tuple(take(2)) for _ in range(take())]
            maps = [tuple(take(3)) for _ in range(take())]
            reads, writes = take(2)
            return {"id": ident, "def": name, "controls": controls, "maps": maps,
                    "reads": reads, "writes": writes}
        sort, parallel = take(2)
        return {"id": ident, "name": name, "sort": sort, "parallel": parallel,
                "children": [node() for _ in range(count)]}

    root = node()
    assert at == len(args), f"{len(args) - at} arguments left in the tree's reply"
    return root
