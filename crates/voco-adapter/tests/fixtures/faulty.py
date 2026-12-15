"""Misbehaving adapter children for the voco-adapter tests.

argv[1] is the role (stt or tts), argv[2] the fault. If VOCO_TEST_PID_FILE
is set, the process writes its pid there first.
"""

import os
import signal
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "samples"))

import voco_proto as proto  # noqa: E402

ROLE = sys.argv[1]
FAULT = sys.argv[2]
CAPS = {"takes_audio": True, "emits_text": True} if ROLE == "stt" else {"takes_text": True, "emits_audio": True}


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
    if FAULT == "hang_after_end":
        wait_for("end")
        time.sleep(60)
        return
    sys.exit(4)


main()
