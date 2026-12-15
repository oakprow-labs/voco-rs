"""Provisional voco adapter wire format (v1), Python standard library only.

Control and event messages are JSON objects, one per line, led by "v".
A message with an "audio" object is followed by audio.samples 32-bit
little-endian floats as raw bytes.
"""

import array
import json
import sys

VERSION = 1

_in = sys.stdin.buffer
_out = sys.stdout.buffer


def _floats(data):
    samples = array.array("f")
    samples.frombytes(data)
    if sys.byteorder == "big":
        samples.byteswap()
    return samples


def send(message, samples=None):
    _out.write(json.dumps(message, separators=(",", ":")).encode("utf-8") + b"\n")
    if samples is not None:
        data = array.array("f", samples)
        if sys.byteorder == "big":
            data.byteswap()
        _out.write(data.tobytes())
    _out.flush()


def receive():
    """Return (message, samples), or (None, None) once stdin is closed."""
    line = _in.readline()
    if not line:
        return None, None
    message = json.loads(line)
    audio = message.get("audio")
    if audio is None:
        return message, None
    size = audio["samples"] * 4
    data = _in.read(size)
    if len(data) != size:
        return None, None
    return message, _floats(data)


def hello(role, capabilities):
    message, _ = receive()
    if message is None or message.get("type") != "hello" or message.get("v") != VERSION:
        sys.exit(2)
    send({"v": VERSION, "type": "hello", "role": role, "capabilities": capabilities})


class Events:
    def __init__(self, stage):
        self.stage = stage
        self.seq = 0
        self.audio_id = 0

    def emit(self, turn_id, kind, samples=None, sample_rate=None):
        if samples is not None:
            kind = dict(kind)
            kind["audio"] = {
                "id": self.audio_id,
                "sample_rate": sample_rate,
                "samples": len(samples),
            }
            self.audio_id += 1
        send(
            {"v": VERSION, "stage": self.stage, "turn_id": turn_id, "seq": self.seq, "kind": kind},
            samples,
        )
        self.seq += 1
