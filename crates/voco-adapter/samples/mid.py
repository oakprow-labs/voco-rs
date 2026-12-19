"""Sample Mid backend for the voco adapter: answers each final user text
with "echo: " and then the text itself, one word at a time, paced in real
time, so a cancel has text to cut off. Partial texts and the other inputs
are read and ignored.

If VOCO_SAMPLE_TRACE names a file, the sample appends "cancel <unix time>"
when it acts on a cancel and "exit" just before it exits.

stdin is read on a helper thread, so the sample ends with os._exit: a normal
interpreter shutdown aborts while that thread is blocked reading stdin.
"""

import collections
import os
import queue
import re
import sys
import threading
import time

import voco_proto as proto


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


def main():
    proto.hello("mid", {"takes_text": True, "emits_text": True})
    events = proto.Events("mid")
    inbox = queue.Queue()
    threading.Thread(target=read_input, args=(inbox,), daemon=True).start()
    work = collections.deque()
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
            if kind == "user_text" and message["text_kind"] == "final":
                turn = message["turn_id"]
                words = re.findall(r"\S*\s+|\S+", message["text"])
                work.append(("text_delta", turn, "echo: "))
                work.extend(("text_delta", turn, word) for word in words)
                work.append(("done", turn, len(words), len(words) + 1))
            elif kind == "end":
                ending = True
            continue
        item = work.popleft()
        if item[0] == "text_delta":
            events.emit(item[1], {"type": "text_delta", "text": item[2]})
            time.sleep(0.01)
        else:
            events.emit(item[1], {"type": "done", "input_tokens": item[2], "output_tokens": item[3]})


main()
sys.stdout.flush()
trace("exit")
os._exit(0)
