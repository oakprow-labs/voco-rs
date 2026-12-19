"""A TTS child whose reader limits a line to 1 MiB before the newline, as the
adapter's own reader does. A longer line is answered with an error message.
On a flush it sends one audio event whose text range covers all text so far,
then done.
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "samples"))

import json  # noqa: E402

import voco_proto as proto  # noqa: E402

MAX_LINE = 1 << 20


def main():
    proto.hello("tts", {"takes_text": True, "emits_audio": True})
    events = proto.Events("tts")
    size = 0
    while True:
        line = sys.stdin.buffer.readline(MAX_LINE + 2)
        if not line:
            return
        if len(line.rstrip(b"\n")) > MAX_LINE or not line.endswith(b"\n"):
            proto.send({"v": 1, "type": "error", "message": "line too long"})
            return
        message = json.loads(line)
        if message["type"] == "end":
            return
        if message["type"] == "text":
            size += len(message["delta"].encode("utf-8"))
        elif message["type"] == "flush":
            kind = {"type": "audio", "audio": None, "covers_text_range": [0, size]}
            events.emit(message["turn_id"], kind, [0.0] * 160, 16000)
            events.emit(message["turn_id"], {"type": "done"})


main()
