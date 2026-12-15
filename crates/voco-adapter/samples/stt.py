"""Sample STT backend for the voco adapter: reports what audio it heard."""

import voco_proto as proto

TURN = 0


def main():
    proto.hello("stt", {"takes_audio": True, "emits_text": True, "sample_rates": [16000]})
    events = proto.Events("stt")
    frames = 0
    count = 0
    total = 0.0
    rate = 16000
    while True:
        message, samples = proto.receive()
        if message is None or message["type"] == "cancel":
            return
        if message["type"] == "audio":
            if frames == 0:
                events.emit(TURN, {"type": "speech_started"})
            frames += 1
            count += len(samples)
            total += sum(samples)
            rate = message["audio"]["sample_rate"]
            events.emit(TURN, {"type": "partial", "text": f"frames={frames}", "stable_prefix_len": 0})
        elif message["type"] == "end":
            events.emit(TURN, {"type": "speech_stopped"})
            text = f"samples={count} sum={total:.3f}"
            end_ms = count * 1000 // rate
            events.emit(TURN, {"type": "final", "text": text, "start_ms": 0, "end_ms": end_ms})
            return


main()
