"""A WebSocket server written from RFC 6455 with only the standard library.

It shares no code with tokio-tungstenite, so it checks what the Rust client
sends against the RFC and not against its own reading of it. Usage:

    ws_peer.py ROLE SCENARIO SESSIONS

It binds a loopback port, prints the port on one line, serves SESSIONS
connections one after another and prints one JSON report per session on
stdout as a single list. Session 0 is the probe the adapters make to read the
capabilities; the last session is the run.
"""
import base64
import hashlib
import json
import signal
import socket
import struct
import sys

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
HELLO_REPLY = {
    "stt": {"takes_audio": True, "emits_text": True, "sample_rates": [16000]},
    "tts": {"takes_text": True, "emits_audio": True, "sample_rates": [16000]},
    "mid": {"takes_text": True, "emits_text": True},
}


def accept_value(key):
    return base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()


assert accept_value("dGhlIHNhbXBsZSBub25jZQ==") == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="


class Closed(Exception):
    pass


class Conn:
    def __init__(self, sock):
        self.sock = sock
        self.buf = b""
        self.close_sent = False
        self.report = {
            "violations": [],
            "key": None,
            "frames": [],
            "messages": [],
            "pongs": [],
            "close_code": None,
        }

    def violate(self, text):
        self.report["violations"].append(text)

    def read_exact(self, n):
        while len(self.buf) < n:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise Closed()
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def handshake(self, scenario):
        while b"\r\n\r\n" not in self.buf:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise Closed()
            self.buf += chunk
        head, _, self.buf = self.buf.partition(b"\r\n\r\n")
        lines = head.decode("latin-1").split("\r\n")
        method, _, version = lines[0].partition(" ")
        if method != "GET" or not lines[0].endswith(" HTTP/1.1"):
            self.violate("request line: " + lines[0])
        headers = {}
        for line in lines[1:]:
            name, _, value = line.partition(":")
            headers[name.strip().lower()] = value.strip()
        if "websocket" not in headers.get("upgrade", "").lower().split(","):
            self.violate("Upgrade header: " + headers.get("upgrade", ""))
        tokens = [t.strip().lower() for t in headers.get("connection", "").split(",")]
        if "upgrade" not in tokens:
            self.violate("Connection header: " + headers.get("connection", ""))
        if headers.get("sec-websocket-version") != "13":
            self.violate("version: " + str(headers.get("sec-websocket-version")))
        if "host" not in headers:
            self.violate("no Host header")
        key = headers.get("sec-websocket-key", "")
        self.report["key"] = key
        try:
            if len(base64.b64decode(key, validate=True)) != 16:
                self.violate("key is not 16 bytes")
        except Exception:
            self.violate("key is not base64")
        if scenario == "status400":
            self.sock.sendall(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            return False
        if scenario == "status200":
            self.sock.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            return False
        accept = accept_value(key)
        if scenario == "badaccept":
            accept = accept_value(key + "x")
        self.sock.sendall(
            (
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
                "Connection: Upgrade\r\nSec-WebSocket-Accept: %s\r\n\r\n" % accept
            ).encode()
        )
        return scenario != "badaccept"

    def frame(self):
        b0, b1 = self.read_exact(2)
        fin, rsv, op = b0 >> 7, (b0 >> 4) & 7, b0 & 15
        masked, n = b1 >> 7, b1 & 127
        form = 7
        if n == 126:
            (n,) = struct.unpack(">H", self.read_exact(2))
            form = 16
            if n < 126:
                self.violate("16-bit length used for %d" % n)
        elif n == 127:
            (n,) = struct.unpack(">Q", self.read_exact(8))
            form = 64
            if n < 65536:
                self.violate("64-bit length used for %d" % n)
        if rsv:
            self.violate("reserved bits set")
        if op not in (0, 1, 2, 8, 9, 10):
            self.violate("opcode %d" % op)
        if op >= 8 and (not fin or n > 125):
            self.violate("control frame fin=%d len=%d" % (fin, n))
        if not masked:
            self.violate("unmasked client frame")
            payload = self.read_exact(n)
        else:
            mask = self.read_exact(4)
            raw = self.read_exact(n)
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(raw)) if n < 4096 else _unmask(raw, mask)
        self.report["frames"].append(
            {"op": op, "len": n, "fin": bool(fin), "masked": bool(masked), "form": form}
        )
        return fin, op, payload

    def message(self):
        """The next data message as (kind, payload), or None once closed."""
        parts, kind = [], None
        while True:
            try:
                fin, op, payload = self.frame()
            except Closed:
                return None
            if op == 9:
                self.send(10, payload)
            elif op == 10:
                self.report["pongs"].append(payload.decode("latin-1"))
            elif op == 8:
                code = struct.unpack(">H", payload[:2])[0] if len(payload) >= 2 else None
                self.report["close_code"] = code
                if not self.close_sent:
                    try:
                        self.send(8, payload)
                    except OSError:
                        pass
                return None
            elif op in (1, 2):
                if kind is not None:
                    self.violate("data frame inside a fragmented message")
                kind, parts = op, [payload]
                if fin:
                    return self.done(kind, parts)
            elif op == 0:
                if kind is None:
                    self.violate("continuation with nothing to continue")
                    continue
                parts.append(payload)
                if fin:
                    return self.done(kind, parts)

    def done(self, kind, parts):
        data = b"".join(parts)
        if kind == 1:
            try:
                return ("text", data.decode("utf-8"))
            except UnicodeDecodeError:
                self.violate("text message is not UTF-8")
                return ("text", "")
        return ("binary", data)

    def send(self, op, payload=b"", fin=True):
        n = len(payload)
        head = bytes([(0x80 if fin else 0) | op])
        if n < 126:
            head += bytes([n])
        elif n < 65536:
            head += bytes([126]) + struct.pack(">H", n)
        else:
            head += bytes([127]) + struct.pack(">Q", n)
        self.sock.sendall(head + payload)
        self.close_sent = self.close_sent or op == 8

    def text(self, obj):
        self.send(1, (obj if isinstance(obj, str) else json.dumps(obj)).encode())

    def close(self):
        self.send(8, struct.pack(">H", 1000))
        while self.message() is not None:
            pass


def _unmask(raw, mask):
    n = len(raw)
    key = (mask * (n // 4 + 1))[:n]
    return (int.from_bytes(raw, "big") ^ int.from_bytes(key, "big")).to_bytes(n, "big")


def describe(kind, data):
    if kind == "text":
        return {"text": json.loads(data)}
    count = len(data) // 4
    first = struct.unpack("<f", data[:4])[0] if count else None
    uniform = all(data[i : i + 4] == data[:4] for i in range(0, len(data), 4))
    return {"binary_len": len(data), "first": first, "uniform": uniform}


def reply_events(role, conn, state, message):
    """The hand-written events a backend of `role` answers to `message`."""
    kind = message.get("type")
    if role == "stt" and kind == "audio":
        n = state["audio"] = state.get("audio", 0) + 1
        conn.text(
            {"v": 1, "stage": "stt", "turn_id": 0, "seq": n - 1,
             "kind": {"type": "partial", "text": "w%d" % n, "stable_prefix_len": 0}}
        )
    if role == "tts" and kind == "flush":
        conn.text(
            {"v": 1, "stage": "tts", "turn_id": 7, "seq": 0, "kind": {
                "type": "audio",
                "audio": {"id": 0, "sample_rate": 16000, "samples": 4},
                "covers_text_range": [0, 1]}}
        )
        conn.send(2, struct.pack("<4f", 0.25, 0.25, 0.25, 0.25))
        conn.text({"v": 1, "stage": "tts", "turn_id": 7, "seq": 1, "kind": {"type": "done"}})
    if role == "mid" and kind == "user_text":
        conn.text(
            {"v": 1, "stage": "mid", "turn_id": 7, "seq": 0,
             "kind": {"type": "text_delta", "text": "hé"}}
        )
        conn.text(
            {"v": 1, "stage": "mid", "turn_id": 7, "seq": 1,
             "kind": {"type": "done", "input_tokens": 1, "output_tokens": 2}}
        )


def finish_stt(conn, scenario):
    final = json.dumps(
        {"v": 1, "stage": "stt", "turn_id": 0, "seq": 9,
         "kind": {"type": "final", "text": "café", "start_ms": 0, "end_ms": 10}},
        ensure_ascii=False,
    ).encode()
    if scenario != "fragment":
        conn.send(1, final)
        return
    cut = final.index("é".encode()) + 1
    conn.send(1, final[:cut], fin=False)
    conn.send(9, b"mid")
    conn.send(0, final[cut : cut + 3], fin=False)
    conn.send(0, final[cut + 3 :], fin=True)


def session(conn, role, scenario, index, last):
    clean = scenario not in ("status400", "status200", "badaccept")
    if not conn.handshake(scenario if last else "ok"):
        return
    first = conn.message()
    if first is None:
        return
    hello = json.loads(first[1])
    conn.report["messages"].append({"text": hello})
    conn.text({"v": 1, "type": "hello", "role": role, "capabilities": HELLO_REPLY[role]})
    if not last or not clean:
        while conn.message() is not None:
            pass
        return
    if scenario == "ping":
        conn.send(9, b"hb")
    state = {}
    while True:
        message = conn.message()
        if message is None:
            return
        kind, data = message
        conn.report["messages"].append(describe(kind, data))
        if kind != "text":
            continue
        parsed = json.loads(data)
        if scenario == "abrupt":
            conn.sock.close()
            return
        reply_events(role, conn, state, parsed)
        if parsed.get("type") == "end":
            break
    if role == "stt":
        finish_stt(conn, scenario)
    conn.close()


def main():
    role, scenario, sessions = sys.argv[1], sys.argv[2], int(sys.argv[3])
    signal.alarm(25)
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", 0))
    server.listen(8)
    print(server.getsockname()[1], flush=True)
    reports = []
    for index in range(sessions):
        sock, _ = server.accept()
        sock.settimeout(10)
        conn = Conn(sock)
        try:
            session(conn, role, scenario, index, index == sessions - 1)
        except (Closed, OSError, socket.timeout) as e:
            conn.report["ended"] = type(e).__name__
        finally:
            sock.close()
        reports.append(conn.report)
    print(json.dumps(reports), flush=True)


main()
