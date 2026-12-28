#!/usr/bin/env python3
"""Measures the compositor it runs in: memory, and what the processor and the frames do while nothing
happens, while a window changes all the time, and while glass lies over that window.

    measure.py [seconds for each part, 8 if left out]

It needs to see the compositor's memory: run it as root if the compositor has capabilities."""
import array, mmap, os, select, socket, struct, sys, tempfile, time

SECONDS = float(sys.argv[1]) if len(sys.argv) > 1 else 8
TICK = os.sysconf("SC_CLK_TCK")


class Client:
    """The little of Wayland that a window needs."""

    def __init__(self):
        name = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
        path = name if name.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], name)
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.pid = struct.unpack("3i", self.socket.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
        self.last, self.rest, self.hear, self.globals = 1, b"", {1: self.display}, {}
        self.registry = self.new(self.announced)
        self.send(1, 1, self.registry)
        self.sync()

    def new(self, hear=None):
        self.last += 1
        if hear:
            self.hear[self.last] = hear
        return self.last

    def send(self, of, request, *arguments, fd=None):
        body = b""
        for a in arguments:
            if isinstance(a, str):
                raw = a.encode() + b"\0"
                body += struct.pack("I", len(raw)) + raw + b"\0" * (-len(raw) % 4)
            else:
                body += struct.pack("I", a & 0xFFFFFFFF)
        data = struct.pack("II", of, (len(body) + 8) << 16 | request) + body
        more = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else []
        self.socket.sendmsg([data], more)

    def read(self, wait):
        if not select.select([self.socket], [], [], wait)[0]:
            return
        data, fds, *_ = socket.recv_fds(self.socket, 65536, 8)
        for fd in fds:
            os.close(fd)
        if not data:
            sys.exit("the compositor closed the connection")
        self.rest += data
        while len(self.rest) >= 8:
            of, head = struct.unpack_from("II", self.rest)
            size = head >> 16
            if len(self.rest) < size:
                break
            body, self.rest = self.rest[8:size], self.rest[size:]
            if of in self.hear:
                self.hear[of](head & 0xFFFF, body)

    def sync(self):
        done = []
        self.send(1, 0, self.new(lambda *_: done.append(1)))
        while not done:
            self.read(1)

    def display(self, event, body):
        if event == 0:
            sys.exit(f"the compositor refused: {body[12:].decode(errors='replace')}")

    def announced(self, event, body):
        if event == 0:
            name, size = struct.unpack_from("II", body)
            self.globals[body[8 : 8 + size - 1].decode()] = name

    def bind(self, interface, version, hear=None):
        own = self.new(hear)
        self.send(self.registry, 0, self.globals[interface], interface, version, own)
        return own


class Window:
    def __init__(self, client, base, shm, name, alpha):
        self.client, self.name, self.alpha = client, name, alpha
        self.frames, self.moving, self.waits, self.size, self.shade = [], False, False, (0, 0), 0
        self.shm, self.ready, self.buffers = shm, False, []
        self.surface = client.new()
        client.send(self.compositor(), 0, self.surface)
        self.xdg = client.new(self.configured)
        client.send(base, 2, self.xdg, self.surface)
        top = client.new(self.sized)
        client.send(self.xdg, 1, top)
        client.send(top, 3, name)
        client.send(top, 2, name)
        client.send(self.surface, 6)

    shared = None

    def compositor(self):
        return Window.shared

    def sized(self, event, body):
        if event == 0:
            w, h = struct.unpack_from("II", body)
            self.wanted = (w or 800, h or 600)

    def configured(self, _, body):
        self.client.send(self.xdg, 4, struct.unpack("I", body)[0])
        if self.wanted != self.size:
            self.size = self.wanted
            self.make()
        self.show()

    def make(self):
        w, h = self.size
        self.buffers = []
        for shade in (0x40, 0xC0):
            a = self.alpha
            pixel = bytes([shade * a // 255, 0x60 * a // 255, (255 - shade) * a // 255, a])
            file = tempfile.TemporaryFile()
            file.write(pixel * (w * h))
            file.flush()
            pool, buffer = self.client.new(), self.client.new()
            self.client.send(self.shm, 0, pool, w * h * 4, fd=file.fileno())
            self.client.send(pool, 0, buffer, 0, w, h, w * 4, 0)
            self.client.send(pool, 1)
            self.buffers.append(buffer)

    def show(self):
        self.shade ^= 1
        w, h = self.size
        self.client.send(self.surface, 1, self.buffers[self.shade], 0, 0)
        self.client.send(self.surface, 9, 0, 0, w, h)
        if self.moving and not self.waits:
            self.waits = True
            self.client.send(self.surface, 3, self.client.new(self.drawn))
        self.client.send(self.surface, 6)

    def drawn(self, *_):
        self.waits = False
        self.frames.append(time.monotonic())
        if self.moving:
            self.show()


def memory(pid):
    with open(f"/proc/{pid}/smaps_rollup") as file:
        of = dict(line.split(":", 1) for line in file if ":" in line and "-" not in line.split()[0])
    return {key: int(of[key].split()[0]) / 1024 for key in ("Rss", "Pss", "Pss_Anon")}


def busy(pid):
    with open(f"/proc/{pid}/stat") as file:
        fields = file.read().rsplit(")", 1)[1].split()
    return int(fields[11]) / TICK, int(fields[12]) / TICK


def part(client, title, window=None):
    if window:
        window.moving = True
        window.show()
    end = time.monotonic() + 1
    while time.monotonic() < end:
        client.read(0.05)
    if window:
        window.frames.clear()
    start, before = time.monotonic(), busy(client.pid)
    while time.monotonic() < start + SECONDS:
        client.read(0.05)
    own, kernel = (b - a for a, b in zip(before, busy(client.pid)))
    spent, took = own + kernel, time.monotonic() - start
    line = f"{title:<18} cpu {spent / took * 100:5.1f} % ({kernel / took * 100:.1f} in the kernel)"
    if window:
        gaps = sorted((b - a) * 1000 for a, b in zip(window.frames, window.frames[1:]))
        if gaps:
            at = lambda share: gaps[min(int(len(gaps) * share), len(gaps) - 1)]
            line += f"  {len(gaps) / took:5.1f} frames/s  {spent * 1000 / len(gaps):5.2f} ms cpu per frame"
            line += f"  gap median {at(0.5):.1f} ms, 99% {at(0.99):.1f} ms"
        else:
            line += "  no frames"
        window.moving = False
    print(line, flush=True)


def main():
    client = Client()
    with open(f"/proc/{client.pid}/comm") as file:
        print(f"{file.read().strip()} (pid {client.pid})")
    print("memory  " + "  ".join(f"{key} {value:.0f} MiB" for key, value in memory(client.pid).items()))
    part(client, "nothing happens")
    base = client.bind("xdg_wm_base", 1, lambda _, body: client.send(base, 3, struct.unpack("I", body)[0]))
    shm = client.bind("wl_shm", 1)
    Window.shared = client.bind("wl_compositor", 4)
    moving = Window(client, base, shm, "measure-moving", 255)
    client.sync()
    part(client, "a window changes", moving)
    Window(client, base, shm, "measure-glass", 128)
    client.sync()
    part(client, "glass beside it", moving)
    print("memory  " + "  ".join(f"{key} {value:.0f} MiB" for key, value in memory(client.pid).items()))


main()
