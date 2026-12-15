"""Sample TTS backend for the voco adapter: 10 ms of tone per byte of text,
paced in real time, so a cancel has audio to cut off.

If VOCO_SAMPLE_TRACE names a file, the sample appends "cancel <unix time>"
when it acts on a cancel and "exit" just before it exits.

stdin is read on a helper thread, so the sample ends with os._exit: a normal
interpreter shutdown aborts while that thread is blocked reading stdin.
"""

import collections
import math
import os
import queue
import sys
import threading
import time

import voco_proto as proto

RATE = 16000
CHUNK = RATE // 100


def read_input(inbox):
    while True:
        message, _ = proto.receive()
        inbox.put(message)
        if message is None:
            return


def trace(line):
    path = os.environ.get("VOCO_SAMPLE_TRACE")
    if path:
        with open(path, "a") as handle:
            handle.write(line + "\n")


def tone(index):
    return [0.25 * math.sin(2.0 * math.pi * 440.0 * (index * CHUNK + i) / RATE) for i in range(CHUNK)]


def main():
    proto.hello("tts", {"takes_text": True, "emits_audio": True, "sample_rates": [RATE]})
    events = proto.Events("tts")
    inbox = queue.Queue()
    threading.Thread(target=read_input, args=(inbox,), daemon=True).start()
    work = collections.deque()
    offset = 0
    ending = False
    while True:
        if ending and not work:
            return
        if work:
            try:
                message = inbox.get_nowait()
            except queue.Empty:
                message = False
        else:
            message = inbox.get()
        if message and message["type"] == "cancel":
            trace(f"cancel {time.time():.6f}")
            return
        if message is None:
            return
        if message:
            kind = message["type"]
            if kind == "text":
                for char in message["delta"]:
                    size = len(char.encode("utf-8"))
                    work.append(("audio", message["turn_id"], offset, offset + size))
                    offset += size
            elif kind == "flush":
                work.append(("done", message["turn_id"]))
            elif kind == "end":
                ending = True
            continue
        item = work.popleft()
        if item[0] == "audio":
            _, turn, start, end = item
            samples = tone(start)
            kind = {"type": "audio", "audio": None, "covers_text_range": [start, end]}
            events.emit(turn, kind, samples, RATE)
            time.sleep(0.01)
        else:
            events.emit(item[1], {"type": "done"})


main()
sys.stdout.flush()
trace("exit")
os._exit(0)
