# Measures Apex and Switchblade in the wlroots compositor that this runs in,
# whose background has to be one plain colour: see README.md.
#
#   linux.py <apex> <its version> <switchblade> <its version>
import array, glob, mmap, os, random, socket, struct, subprocess, sys, time

ROUNDS, OPENS = 3, 20


class Screen:
    """The pixels of the first output, as they change (wlr-screencopy)."""

    def __init__(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(f"{os.environ['XDG_RUNTIME_DIR']}/{os.environ['WAYLAND_DISPLAY']}")
        self.last, self.bytes, self.buffer = 1, b'', None
        registry = self.new()
        self.send(1, 1, struct.pack('I', registry))
        found = {}
        for at, op, body in self.until_done():
            if (at, op) == (registry, 0):
                number, length = struct.unpack_from('II', body)
                interface = body[8:7 + length].decode()
                found.setdefault(interface, (number, struct.unpack_from('I', body, 8 + (length + 3) // 4 * 4)[0]))
        def bind(interface, version):
            text = interface.encode() + b'\0'
            text += b'\0' * (-len(text) % 4)
            number, have = found[interface]
            at = self.new()
            self.send(registry, 0, struct.pack('II', number, len(interface) + 1) + text + struct.pack('II', min(version, have), at))
            return at
        self.shm, self.output = bind('wl_shm', 1), bind('wl_output', 1)
        self.manager = bind('zwlr_screencopy_manager_v1', 3)

    def new(self):
        self.last += 1
        return self.last

    def send(self, at, op, body=b'', fd=None):
        extra = [] if fd is None else [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array('i', [fd]))]
        self.sock.sendmsg([struct.pack('II', at, (8 + len(body)) << 16 | op) + body], extra)

    def events(self):
        while True:
            while len(self.bytes) >= 8:
                at, word = struct.unpack_from('II', self.bytes)
                if len(self.bytes) < word >> 16:
                    break
                body, self.bytes = self.bytes[8:word >> 16], self.bytes[word >> 16:]
                if (at, word & 0xFFFF) == (1, 0):
                    sys.exit(f'the compositor refused: {body}')
                yield at, word & 0xFFFF, body
            self.bytes += self.sock.recv(65536)

    def until_done(self):
        callback = self.new()
        self.send(1, 0, struct.pack('I', callback))
        for event in self.events():
            if event[0] == callback:
                return
            yield event

    def ask(self, damaged):
        """Ask for the pixels: as they are, or once they have changed."""
        frame = self.new()
        self.send(self.manager, 0, struct.pack('IiI', frame, 0, self.output))
        for at, op, body in self.events():
            if (at, op) == (frame, 0):
                form, self.width, self.height, self.stride = struct.unpack('IIII', body)
                size = self.stride * self.height
            if (at, op) == (frame, 6):
                break
        if self.buffer is None:
            fd = os.memfd_create('screen')
            os.ftruncate(fd, size)
            self.pixels = mmap.mmap(fd, size)
            pool, self.buffer = self.new(), self.new()
            self.send(self.shm, 0, struct.pack('Ii', pool, size), fd)
            self.send(pool, 0, struct.pack('IiiiiI', self.buffer, 0, self.width, self.height, self.stride, form))
        self.send(frame, 2 if damaged else 0, struct.pack('I', self.buffer))
        return frame

    def wait(self, frame, limit):
        self.sock.settimeout(limit)
        try:
            for at, op, _ in self.events():
                if at == frame and op in (2, 3):
                    self.send(frame, 1)
                    return op == 2
        except TimeoutError:
            return False
        finally:
            self.sock.settimeout(None)

    def covered(self):
        """How much of the middle of the screen is not the background."""
        plain, count, hits = self.pixels[:3], 0, 0
        for y in range(self.height * 3 // 10, self.height * 4 // 10, 7):
            for x in range(self.width * 4 // 10, self.width * 6 // 10, 7):
                at = y * self.stride + x * 4
                count, hits = count + 1, hits + (self.pixels[at:at + 3] != plain)
        return hits / count

    def until(self, there, limit=3):
        """Wait until a window is there, or gone. Returns when that was."""
        end = time.perf_counter() + limit
        damaged = False
        while (left := end - time.perf_counter()) > 0:
            if self.wait(self.ask(damaged), left):
                now = time.perf_counter()
                if (self.covered() > .9) == there:
                    return now
            damaged = True
        return None


def processes(name):
    """The programs of this name, and every process they started."""
    parents = {}
    for path in glob.glob('/proc/[0-9]*/stat'):
        try:
            text = open(path).read()
        except OSError:
            continue
        pid, rest = text.split(' (', 1)
        called, rest = rest.rsplit(') ', 1)
        parents[int(pid)] = (int(rest.split()[1]), called)
    ids = {pid for pid, (_, called) in parents.items() if called == name}
    while more := {pid for pid, (parent, _) in parents.items() if parent in ids} - ids:
        ids |= more
    return ids


def read(path):
    try:
        return open(path).read()
    except OSError:  # It has just ended.
        return ''


def memory(name):
    """What they have to themselves, in MB."""
    lines = [line.split() for pid in processes(name) for line in read(f'/proc/{pid}/smaps_rollup').splitlines()]
    return sum(int(line[1]) for line in lines if line[0].startswith('Private_')) * 1024 / 1e6


def busy(name):
    """How long they have run on a processor, in nanoseconds."""
    threads = [path for pid in processes(name) for path in glob.glob(f'/proc/{pid}/task/*/schedstat')]
    return sum(int(text.split()[0]) for text in map(read, threads) if text)


def press(*keys):
    subprocess.run(['wtype', *keys])


def opened(screen, toggle, search):
    """From the command to its window on the screen, in ms."""
    screen.until(False)
    frame = screen.ask(True)
    start = time.perf_counter()
    subprocess.Popen(toggle, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    took = None
    while (left := start + 3 - time.perf_counter()) > 0:
        if screen.wait(frame, left):
            now = time.perf_counter()
            if screen.covered() > .9:
                took = (now - start) * 1000
                break
        frame = screen.ask(True)
    time.sleep(.5)
    if search:
        press('-d', '60', 'set')
        press('-k', 'Escape')
        time.sleep(.2)
    press('-k', 'Escape')
    if screen.until(False, 1) is None:
        subprocess.run(toggle, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        screen.until(False, 1)
    time.sleep(random.uniform(.5, .9))
    return took


apex, version, switchblade, rival = sys.argv[1:]
launchers = [
    dict(name='Apex', version=version, start=[apex, 'daemon'], toggle=[apex], times=[]),
    dict(name='Switchblade', version=rival, start=[switchblade, '--background'], toggle=[switchblade, '--toggle'], times=[]),
]
screen = Screen()
for i in range(ROUNDS):
    for l in launchers:
        program = os.path.basename(l['start'][0])
        daemon = subprocess.Popen(l['start'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(10)
        # Now and then with a search, as a person would.
        l['times'] += [opened(screen, l['toggle'], n % 5 == 4) for n in range(OPENS)]
        if i == ROUNDS - 1:
            time.sleep(30)
            before = busy(program)
            time.sleep(180)
            l['rest'] = (busy(program) - before) / 180e9 * 100
            l['memory'] = memory(program)
            subprocess.run(l['toggle'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(1)
            subprocess.run(['grim', f"target/compare/{l['name']}.png"])
        daemon.terminate()
        daemon.wait()
        time.sleep(2)

print('| | Version | Command to pixels | 19 of 20 within | Memory while hidden | Processor at rest | On disk |')
print('|---|---|---|---|---|---|---|')
for l in launchers:
    times = sorted(t for t in l['times'] if t)
    middle, most = times[len(times) // 2], times[len(times) * 19 // 20]
    disk = os.path.getsize(l['start'][0]) / 1e6
    print(f"| {l['name']} | {l['version']} | {middle:.1f} ms | {most:.1f} ms | {l['memory']:.1f} MB | {l['rest']:.3f} % | {disk:.1f} MB |")
print()
for l in launchers:
    times = sorted(t for t in l['times'] if t)
    print(f"{l['name']}, {len(times)} of {len(l['times'])} opens:", *(f'{t:.1f}' for t in times))
    print()
