import bisect
import contextlib
from http.client import HTTPConnection, HTTPResponse
import json
import pathlib
import selectors
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.parse

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from capture import ANCHOR_NS as ORIGIN, PRESSURE, RunData, read_table


DRIVER = sys.argv.pop(1)
SPEC = "gp-run 1\ncore ng-solver cap-ms 10\nend-ms 2200\nevent at-ms 1200 trunk 1000 legs standing\nvariant none\n"
LOOPBACK_ORIGIN = "http://localhost:5173"


def command(*arguments):
    return subprocess.check_output([DRIVER, *arguments], text=True, timeout=120).strip().split(" ", 2)


def recording(spec, out, *flags):
    word, spec_id, directory = command("run", spec, "--out", out, *flags)
    assert word == "complete" and pathlib.Path(directory) == out / spec_id
    run = RunData.open(out / spec_id)
    assert run.summary.spec_id == spec_id and run.summary.fault is None
    return run


def timed_rows(run):
    steps = [ORIGIN + head.end_ns for head in run.seals]
    _, width, words = read_table(run.directory / "lens.npy", "Q")
    assert width == 6
    rows = (tuple(words[i:i + width]) for i in range(0, len(words), width))
    return [(steps[bisect.bisect_left(steps, row[1] if row[3] == 2 else row[2])], row) for row in rows]


@contextlib.contextmanager
def server(spec, *flags, expected_exit=0):
    process = subprocess.Popen([DRIVER, "stream", spec, "--port", "0", *flags], stdout=subprocess.PIPE, text=True)
    try:
        with selectors.DefaultSelector() as ready:
            ready.register(process.stdout, selectors.EVENT_READ)
            assert ready.select(120), "the host did not announce its port"
        line = process.stdout.readline().strip()
        prefix = "listening http://127.0.0.1:"
        assert line.startswith(prefix), line
        yield urllib.parse.urlsplit(line.split(" ")[1]).port
        assert process.wait(10) == expected_exit
    finally:
        if process.poll() is None:
            process.kill()
        process.wait()
        process.stdout.close()


@contextlib.contextmanager
def connection(port):
    http = HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        yield http
    finally:
        http.close()


@contextlib.contextmanager
def events(port, origin=LOOPBACK_ORIGIN):
    with connection(port) as http:
        http.request("GET", "/events", headers={"Origin": origin})
        with http.getresponse() as response:
            assert (response.status, response.getheader("Content-Type")) == (200, "text/event-stream")
            assert response.getheader("Access-Control-Allow-Origin") == origin
            assert response.getheader("Vary") == "Origin"
            yield response


def event(stream):
    name = stream.readline().decode().removesuffix("\n")
    data = stream.readline().decode().removesuffix("\n")
    assert name.startswith("event: ") and data.startswith("data: ") and stream.readline() == b"\n", (name, data)
    return name[7:], json.loads(data[6:])


def control(port, word, status=200, *, origin=None):
    with connection(port) as http:
        headers = {} if origin is None else {"Origin": origin}
        http.request("POST", "/pace", body=word, headers=headers)
        with http.getresponse() as response:
            assert response.status == status, (word, response.status)
            if origin is not None:
                assert response.getheader("Access-Control-Allow-Origin") == origin
                assert response.getheader("Vary") == "Origin"
            data = json.load(response)
            if status == 400:
                assert data == {"error": "invalid pace"}, data
            return data


def post_parts(port, headers, body, fragments=()):
    with socket.create_connection(("127.0.0.1", port), timeout=5) as peer:
        for part in ["POST /pace HTTP/1.1\r\n", *headers, "\r\n", body, *fragments]:
            peer.sendall(part.encode())
        peer.shutdown(socket.SHUT_WR)
        with HTTPResponse(peer) as response:
            response.begin()
            return response.status, response.getheader("Access-Control-Allow-Origin"), response.read()


def timed_row(data):
    assert len(data["row"]) == 6 and all(isinstance(word, str) and word.isdecimal() for word in data["row"])
    return int(data["time_ns"]), tuple(map(int, data["row"]))


def until(stream, rows, stop):
    while True:
        name, data = event(stream)
        if name == "observation":
            rows.append(timed_row(data))
        if stop(name, data):
            return data
        assert name in ("heartbeat", "observation"), (name, data)


def through_end(stream, rows):
    end = until(stream, rows, lambda name, _: name == "end")
    assert stream.read() == b""
    return end


class LiveRun(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        out = pathlib.Path(tmp.name)
        cls.spec = out / "input"
        cls.spec.write_text(SPEC)
        cls.arena = recording(cls.spec, out / "bedside")
        cls.bedside = recording(cls.spec, out, "--lens", "bedside")
        cls.arena_rows = timed_rows(cls.arena)
        cls.bedside_rows = timed_rows(cls.bedside)
        cls.sidecar = json.loads((cls.bedside.directory / "lens.json").read_bytes())

    def test_capture_identity_survives_overlapping_roots_and_plain_replay(self):
        root = self.spec.parent
        self.assertNotEqual(self.arena.summary.spec_id, self.bedside.summary.spec_id)
        self.assertEqual(self.arena.spec_text, SPEC)
        self.assertEqual(self.bedside.spec_text, SPEC.replace("variant none", "lens bedside\nvariant none"))
        self.assertNotIn("lens.json", self.arena.summary.files)
        self.assertIn("lens.json", self.bedside.summary.files)
        self.assertEqual(self.arena.seals, self.bedside.seals)
        self.assertEqual(self.arena.applied, self.bedside.applied)
        self.assertTrue(self.bedside.applied)
        self.assertEqual([c["channel"] for c in self.sidecar["channels"]], [0, 1])
        for channel, (row, window) in zip(self.sidecar["channels"], self.bedside.catalogue.lens, strict=True):
            self.assertEqual((channel["row"], int(channel["window_ns"])), (row, window))
            self.assertEqual((channel["statistic"], window), ("sample", 10_000_000))
            self.assertTrue(channel["method"])
        identity = self.arena.directory / "summary.txt"
        for first, second in [("arena", "bedside"), ("bedside", "arena")]:
            out = root / f"first-{first}"
            for choice in (first, second):
                run = recording(self.spec, out, "--lens", choice)
                saved = run.directory / "spec.txt"
                expected = getattr(self, choice)
                self.assertEqual(run.summary.files, expected.summary.files)
                self.assertEqual(command("run", saved, "--out", out), ["present", run.summary.spec_id, str(run.directory)])
                for path, flags in [(saved, []), (self.spec, ["--lens", choice])]:
                    self.assertEqual(command("status", "--out", out, "--identity", identity, *flags, path),
                                     ["present", run.summary.spec_id, str(path)])

    def test_default_real_time_and_unbounded_match_every_word_and_accepted_clock(self):
        self.assertEqual(self.arena.summary.last_seal, self.bedside.summary.last_seal)
        self.assertEqual(self.arena.summary.run_identity, self.bedside.summary.run_identity)
        pressure_index = [c["row"] for c in self.sidecar["channels"]].index(PRESSURE)
        pressure = [row for _, row in self.bedside_rows if row[0] == pressure_index]
        self.assertTrue(all(b[1] - a[1] == 10_000_000 for a, b in zip(pressure, pressure[1:])))
        self.assertGreater(len(set(row[4] for row in pressure)), 100)
        for flags, pace in [((), 1), (("--pace", "unbounded"), "unbounded")]:
            with self.subTest(pace=pace), server(self.spec, "--wait-for-client", *flags) as port:
                with socket.create_connection(("127.0.0.1", port)) as incomplete:
                    incomplete.sendall(b"GET /events HTTP/1.1\r\n")
                    started = time.monotonic()
                    with events(port) as client:
                        name, header = event(client)
                        self.assertEqual((name, header["pace"], int(header["time_ns"])), ("header", pace, ORIGIN))
                        self.assertEqual(header["schema"], "gp-observations/1")
                        self.assertTrue(header["synthetic"])
                        self.assertEqual(header["lens"], "bedside")
                        self.assertEqual(header["period_ns"], "10000000")
                        self.assertEqual(header["columns"], ["channel", "collected_ns", "available_ns", "tag", "hi", "lo"])
                        self.assertEqual(header["spec_id"], self.bedside.summary.spec_id)
                        self.assertEqual(header["run_identity"], self.bedside.summary.run_identity)
                        self.assertEqual([c["unit"] for c in header["channels"]], ["1/s", "mmHg"])
                        self.assertEqual({k: header[k] for k in self.sidecar}, self.sidecar)
                        self.assertEqual([c["row"] for c in header["channels"]], [
                            "algebraic/CV/rate/body", "algebraic/CV/blood pressure/systemic arteries",
                        ])
                        rows = []
                        end = through_end(client, rows)
                        self.assertEqual(rows, self.bedside_rows)
                        self.assertEqual(end["time_ns"], self.bedside.summary.end["time_ns"])
                        self.assertEqual(end["seal"], self.bedside.summary.last_seal)
                        if pace == 1:
                            elapsed = time.monotonic() - started
                            self.assertGreaterEqual(elapsed + 0.025, (int(end["time_ns"]) - ORIGIN) / 1e9)

    def test_late_join_starts_at_its_header_and_hears_the_clock_between_windows(self):
        with server(self.spec, "--lens", "arena", "--wait-for-client") as port, events(port) as early:
            _, first = event(early)
            self.assertEqual(first["spec_id"], self.arena.summary.spec_id)
            prefix = []
            moving = until(early, prefix, lambda name, d: name == "heartbeat" and int(d["time_ns"]) > ORIGIN)
            self.assertTrue(prefix)
            with events(port) as late:
                name, header = event(late)
                joined = int(header["time_ns"])
                self.assertEqual(name, "header")
                self.assertEqual(header["run_identity"], first["run_identity"])
                self.assertGreaterEqual(joined, int(moving["time_ns"]))
                rows = []
                beat = until(late, rows, lambda name, d: name == "heartbeat" and int(d["time_ns"]) > joined)
                self.assertEqual(beat["pace"], 1)
                self.assertEqual(through_end(late, rows)["seal"], self.arena.summary.last_seal)
                self.assertEqual(rows, [(t, row) for t, row in self.arena_rows if t > joined])
                self.assertTrue(rows)
                self.assertTrue(all(row[1] > joined for _, row in rows))

    def test_the_issuing_head_is_due_before_first_intermediate_and_final_publication(self):
        spec = self.spec.with_name("deadlines")
        spec.write_text("gp-run 1\ncore ng-solver cap-ms 10\nend-ms 1000\nvariant none\n")
        rate = 0.02
        with server(spec, "--wait-for-client", "--pace", str(rate)) as port:
            self.assertEqual(control(port, str(rate))["time_ns"], str(ORIGIN))
            started = time.monotonic()
            with events(port) as client:
                self.assertEqual(event(client)[0], "header")
                base = ORIGIN
                sample_heads = set()
                while True:
                    name, data = event(client)
                    head = int(data["time_ns"])
                    self.assertGreaterEqual(time.monotonic() - started, (head - base) / 1e9 / rate)
                    if name == "observation":
                        sample_heads.add(head)
                        if rate == 0.02 and head >= ORIGIN + 30_000_000:
                            started = time.monotonic()
                            rate = 4
                            base = int(control(port, str(rate))["time_ns"])
                    if name == "end":
                        break
                self.assertGreaterEqual(len(sample_heads), 4)
                self.assertGreaterEqual(head, ORIGIN + 1_000_000_000)

    def test_http_host_origin_and_fragmented_fixed_length_pace(self):
        with server(self.spec, "--pace", "pause") as port:
            host = f"Host: 127.0.0.1:{port}\r\n"
            origin = f"Origin: {LOOPBACK_ORIGIN}\r\n"
            length = "Content-Length: 5\r\n"
            for name in ["LOCALHOST", "LocalHost"]:
                self.assertEqual(post_parts(port, [f"Host: {name}:{port}\r\n", length], "pause")[0], 200)
            for hosts in [[], [host, host], ["Host: \r\n"], [f"Host: LocalHost:{port + 1}\r\n"],
                          [host, "\tcontinued\r\n"]]:
                self.assertEqual(post_parts(port, [*hosts, length], "pause")[0], 400)
            for invalid in ["https://example.invalid", "http://[::2]", "http://[::1]:", "http://::1"]:
                self.assertEqual(post_parts(port, [host, f"Origin: {invalid}\r\n", length], "pause")[:2],
                                 (403, None), invalid)
            self.assertEqual(post_parts(port, [host, "Transfer-Encoding: chunked\r\n"], "")[0], 400)
            self.assertEqual(post_parts(port, [host], "")[0], 411)
            self.assertEqual(post_parts(port, [host, "Content-Length: 65\r\n"], "")[0], 413)
            status, cors, data = post_parts(port, [host, origin, length], "never")
            self.assertEqual((status, cors, json.loads(data)), (400, LOOPBACK_ORIGIN, {"error": "invalid pace"}))
            self.assertEqual(post_parts(port, [host, origin, length], "p")[:2], (400, LOOPBACK_ORIGIN))
            status, cors, data = post_parts(port, [host, origin, "Content-Len", "gth: 5\r\n"], "p", ["ause"])
            self.assertEqual((status, cors, json.loads(data)["pace"]), (200, LOOPBACK_ORIGIN, 0))
            control(port, "unbounded")

    def test_loopback_origins_can_read_events_and_both_pace_responses(self):
        with server(self.spec, "--pace", "pause") as port:
            for origin in ["http://[::1]", "https://[::1]", "http://[::1]:5173", "https://[::1]:8443",
                           "http://LocalHost:5173", "http://127.0.0.1:5173"]:
                with self.subTest(origin=origin):
                    self.assertEqual(control(port, "pause", origin=origin)["pace"], 0)
                    control(port, "bad", 400, origin=origin)
                    with events(port, origin) as client:
                        self.assertEqual(event(client)[0], "header")
            control(port, "unbounded")

    def test_only_explicit_zero_paces_pause_a_running_clock(self):
        rate = 0.25
        with server(self.spec, "--wait-for-client", "--pace", str(rate)) as port, events(port) as client:
            self.assertEqual(event(client)[1]["pace"], rate)
            rows = []
            moving = until(client, rows, lambda n, d: n == "observation" and int(d["time_ns"]) > ORIGIN)
            for invalid in ["-1e-324", "1e-400", "-0", "-0.0", "NaN", "inf", "-1", "unknown"]:
                control(port, invalid, 400)
            with events(port) as late:
                name, header = event(late)
                self.assertEqual((name, header["pace"]), ("header", rate))
                self.assertGreaterEqual(int(header["time_ns"]), int(moving["time_ns"]))
            for zero in ["0", "0.0", "0e0", "pause"]:
                self.assertEqual(control(port, zero)["pace"], 0, zero)
                self.assertEqual(control(port, "resume")["pace"], rate)
            control(port, "unbounded")
            self.assertEqual(through_end(client, rows)["seal"], self.bedside.summary.last_seal)
            self.assertEqual(rows, self.bedside_rows)

    def test_a_solver_fault_terminates_the_stream_before_eof(self):
        spec = self.spec.with_name("fault")
        spec.write_text("gp-run 1\ncore reference step-us 10000 floor-us 10000 absolute 0.0000000000000001 relative 0\n"
                        "end-ms 2200\nvariant none\n")
        with server(spec, "--wait-for-client", "--pace", "unbounded", expected_exit=3) as port, events(port) as client:
            self.assertEqual(event(client)[0], "header")
            rows = []
            fault = until(client, rows, lambda name, _: name == "fault")
            self.assertIn("NoAdmissibleStep", fault["reason"])
            self.assertEqual(int(fault["time_ns"]), ORIGIN)
            self.assertEqual(len(rows), 2)
            self.assertEqual(client.read(), b"")

    def test_pause_resume_and_faster_rates_preserve_the_whole_stream(self):
        with server(self.spec, "--pace", "0.0") as port, events(port) as client:
            self.assertEqual(event(client)[1]["pace"], 0)
            self.assertEqual(event(client), ("heartbeat", {"time_ns": str(ORIGIN), "pace": 0}))
            self.assertEqual(control(port, "resume")["pace"], 1)
            rows = []
            until(client, rows, lambda n, d: n == "observation" and int(d["time_ns"]) > ORIGIN + 30_000_000)
            fast = control(port, "4")
            self.assertEqual(fast["pace"], 4)
            until(client, rows, lambda n, d: n == "observation" and int(d["time_ns"]) > int(fast["time_ns"]) + 30_000_000)
            paused = control(port, "pause")
            with events(port) as late:
                self.assertEqual(event(late)[1]["time_ns"], paused["time_ns"])
                for _ in range(2):
                    self.assertEqual(event(late), ("heartbeat", paused))
                until(client, rows, lambda n, d: n == "heartbeat" and d == paused)
                self.assertEqual(control(port, "resume")["pace"], 4)
                until(client, rows, lambda n, d: n == "observation" and int(d["time_ns"]) > int(paused["time_ns"]))
                self.assertEqual(control(port, "unbounded")["pace"], "unbounded")
                self.assertEqual(through_end(client, rows)["seal"], self.bedside.summary.last_seal)
                suffix = []
                self.assertEqual(through_end(late, suffix)["seal"], self.bedside.summary.last_seal)
                self.assertEqual(suffix, [(t, row) for t, row in self.bedside_rows if t > int(paused["time_ns"])])
            self.assertEqual(rows, self.bedside_rows)


if __name__ == "__main__":
    unittest.main(verbosity=2)
