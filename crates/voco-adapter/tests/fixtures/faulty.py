"""Misbehaving adapter children for the voco-adapter tests.

argv[1] is the role (stt, mid or tts), argv[2] the fault. If VOCO_TEST_PID_FILE
is set, the process writes its pid there first. If VOCO_TEST_TRACE is set,
the flood fault appends "sent <n>" after each frame it has written and
"cancel <unix time>" when it reads a cancel.
"""

import os
import signal
import sys
import threading
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "samples"))

import voco_proto as proto  # noqa: E402

ROLE = sys.argv[1]
FAULT = sys.argv[2]
CAPS = {
    "stt": {"takes_audio": True, "emits_text": True},
    "mid": {"takes_text": True, "emits_text": True},
    "tts": {"takes_text": True, "emits_audio": True},
}[ROLE]


def die():
    os.kill(os.getpid(), getattr(signal, "SIGKILL", signal.SIGTERM))
    time.sleep(60)


def wait_for(kind):
    while True:
        message, _ = proto.receive()
        if message is None or message["type"] == kind:
            return message


def first_event():
    if ROLE == "stt":
        proto.Events("stt").emit(0, {"type": "speech_started"})
    elif ROLE == "mid":
        proto.Events("mid").emit(0, {"type": "text_delta", "text": "x"})
    else:
        kind = {"type": "audio", "audio": None, "covers_text_range": [0, 1]}
        proto.Events("tts").emit(0, kind, [0.0] * 160, 16000)


def read_slowly():
    """Read each message after a pause, check the seq order, and answer a
    flush with one audio event covering all text so far, then done."""
    events = proto.Events(ROLE)
    expected = 0
    size = 0
    while True:
        message, _ = proto.receive()
        if message is None or message["type"] == "end":
            return
        time.sleep(0.002)
        if message["seq"] != expected:
            proto.send({"v": 1, "type": "error", "message": f"seq {message['seq']}, expected {expected}"})
            wait_for("end")
            return
        expected += 1
        if message["type"] == "text":
            size += len(message["delta"].encode("utf-8"))
        elif message["type"] == "flush":
            kind = {"type": "audio", "audio": None, "covers_text_range": [0, size]}
            events.emit(message["turn_id"], kind, [0.0] * 160, 16000)
            events.emit(message["turn_id"], {"type": "done"})


FLOOD_FRAMES = 1000
FLOOD_SAMPLES = 2400


def trace(line):
    path = os.environ.get("VOCO_TEST_TRACE")
    if path:
        with open(path, "a") as handle:
            handle.write(line + "\n")


def flood_samples(index):
    return [((index * 31 + i) % 1024) / 1024 - 0.5 for i in range(FLOOD_SAMPLES)]


def watch_for_cancel():
    while True:
        message, _ = proto.receive()
        if message is None:
            os._exit(0)
        if message["type"] == "cancel":
            trace(f"cancel {time.time():.6f}")
            os._exit(0)


def flood():
    """Once the first text arrives, write FLOOD_FRAMES audio frames as fast
    as the pipe takes them, then done, while a helper thread reads stdin."""
    message = wait_for("text")
    if message is None:
        return
    threading.Thread(target=watch_for_cancel, daemon=True).start()
    events = proto.Events("tts")
    turn = message["turn_id"]
    for index in range(FLOOD_FRAMES):
        kind = {"type": "audio", "audio": None, "covers_text_range": [0, 1]}
        events.emit(turn, kind, flood_samples(index), 48000)
        trace(f"sent {index}")
    events.emit(turn, {"type": "done"})
    time.sleep(60)
    os._exit(0)


def close_stdin():
    """Once the first text arrives, close stdin, send one audio event, and
    after a pause a second one and done, then exit."""
    message = wait_for("text")
    if message is None:
        return
    sys.stdin.close()
    try:
        os.close(0)
    except OSError:
        pass
    events = proto.Events("tts")
    turn = message["turn_id"]
    kind = {"type": "audio", "audio": None, "covers_text_range": [0, 1]}
    events.emit(turn, kind, [0.0] * 160, 16000)
    time.sleep(0.3)
    events.emit(turn, kind, [0.0] * 160, 16000)
    events.emit(turn, {"type": "done"})
    sys.stdout.flush()
    os._exit(0)


def main():
    pid_file = os.environ.get("VOCO_TEST_PID_FILE")
    if pid_file:
        with open(pid_file, "w") as handle:
            handle.write(str(os.getpid()))
    if FAULT == "exit_at_start":
        sys.exit(3)
    if FAULT == "silent":
        time.sleep(60)
        return
    if FAULT == "bad_version":
        proto.receive()
        proto.send({"v": 2, "type": "hello", "role": ROLE, "capabilities": CAPS})
        wait_for("end")
        return
    proto.hello(ROLE, CAPS)
    if FAULT == "clean":
        wait_for("end")
        return
    if FAULT == "malformed":
        sys.stdout.buffer.write(b'{"v":1,"stage":\n')
        sys.stdout.buffer.flush()
        wait_for("end")
        return
    if FAULT == "die_mid_turn":
        first_event()
        die()
    if FAULT == "close_stdout":
        first_event()
        sys.stdout.close()
        try:
            os.close(1)
        except OSError:
            pass
        wait_for("end")
        time.sleep(60)
        return
    if FAULT in ("ignore_cancel", "stop_reading"):
        first_event()
        time.sleep(60)
        return
    if FAULT == "slow_reader":
        read_slowly()
        return
    if FAULT == "flood":
        flood()
        return
    if FAULT == "close_stdin":
        close_stdin()
        return
    if FAULT == "close_stdin_at_once":
        sys.stdin.close()
        try:
            os.close(0)
        except OSError:
            pass
        time.sleep(60)
        return
    if FAULT == "hang_after_end":
        wait_for("end")
        time.sleep(60)
        return
    sys.exit(4)


main()
