"""A stdlib-only reference peer for the Anthropic streaming middle.

It is written from the public Messages API pages, restated here in our own
words, and shares no code with the middle:
  https://docs.anthropic.com/en/api/messages
  https://docs.anthropic.com/en/api/messages-streaming
  https://docs.anthropic.com/en/docs/build-with-claude/prompt-caching

Request: POST /v1/messages with the headers x-api-key, anthropic-version and
content-type application/json, and a JSON body of model, max_tokens, stream
true, an optional system string, and messages holding the user turn. The peer
answers 400 naming the first rule the request breaks.

Response: a server-sent-event stream. Each event is an `event:` line, a
`data:` line holding JSON, and a blank line. A reply runs message_start (with
usage.input_tokens), content_block_start, content_block_delta events carrying
text_delta, content_block_stop, message_delta (with cumulative
usage.output_tokens) and message_stop. Ping events may appear anywhere, and an
error event may end the stream.

It prints its port on the first stdout line, then serves until killed.
"""

import argparse
import http.server
import json
import sys
import time

ARGS = None
EOL = "\n"


def event(name, data):
    return f"event: {name}{EOL}data: {json.dumps(data, ensure_ascii=False)}{EOL}{EOL}"


def message_start(input_tokens):
    return event(
        "message_start",
        {
            "type": "message_start",
            "message": {
                "id": "msg_01",
                "type": "message",
                "role": "assistant",
                "content": [],
                "model": ARGS.model,
                "stop_reason": None,
                "stop_sequence": None,
                "usage": {"input_tokens": input_tokens, "output_tokens": 1},
            },
        },
    )


def block_start():
    return event(
        "content_block_start",
        {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
    )


def ping():
    return event("ping", {"type": "ping"})


def delta(text):
    return event(
        "content_block_delta",
        {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}},
    )


def block_stop():
    return event("content_block_stop", {"type": "content_block_stop", "index": 0})


def message_delta(output_tokens):
    return event(
        "message_delta",
        {
            "type": "message_delta",
            "delta": {"stop_reason": "end_turn", "stop_sequence": None},
            "usage": {"output_tokens": output_tokens},
        },
    )


def message_stop():
    return event("message_stop", {"type": "message_stop"})


def error_event():
    return event(
        "error",
        {"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}},
    )


def reply(params, tail=True):
    pieces = [message_start(params["input"]), block_start(), ping()]
    if params.get("keepalive"):
        pieces += [EOL, f": keepalive{EOL}{EOL}"]
    for text in params["deltas"]:
        pieces.append(delta(text))
        if params.get("keepalive"):
            pieces += [EOL, f": keepalive{EOL}{EOL}"]
    if tail:
        pieces += [block_stop(), message_delta(params["output"])]
        for extra in params.get("later_outputs", []):
            pieces.append(message_delta(extra))
        pieces.append(message_stop())
    return pieces


def big_line(params):
    prefix = 'data: {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "'
    suffix = '"}}'
    filler = "x" * (params["line_len"] - len(prefix) - len(suffix))
    line = prefix + filler + suffix
    assert len(line) == params["line_len"]
    return [
        message_start(1),
        block_start(),
        f"event: content_block_delta{EOL}{line}{EOL}{EOL}",
        message_delta(1),
        message_stop(),
    ]


def transcript(scenario, params):
    if scenario == "reply":
        return reply(params)
    if scenario == "error":
        return reply(params, tail=False) + [error_event()]
    if scenario == "truncated":
        return reply(params, tail=False)
    if scenario == "big":
        return big_line(params)
    raise ValueError(scenario)


def chunks(pieces, mode):
    if mode == "event":
        return pieces
    raw = "".join(pieces).encode("utf-8")
    if mode == "byte":
        return [raw[i : i + 1] for i in range(len(raw))]
    if mode == "prefix":
        cut = raw.index(b"data:") + 2
    elif mode == "char":
        cut = next(i for i, b in enumerate(raw) if b >= 0xC0) + 1
    elif mode == "bulk":
        return [raw[i : i + 65536] for i in range(0, len(raw), 65536)]
    else:
        raise ValueError(mode)
    return [raw[:cut], raw[cut:]]


def violation(handler, body):
    a = ARGS
    if handler.command != "POST":
        return f"method must be POST, got {handler.command}"
    if handler.path != "/v1/messages":
        return f"path must be /v1/messages, got {handler.path}"
    if handler.headers.get("x-api-key") != a.api_key:
        return "x-api-key header missing or wrong"
    if handler.headers.get("anthropic-version") != a.expect_version:
        return f"anthropic-version must be {a.expect_version}, got {handler.headers.get('anthropic-version')}"
    if not (handler.headers.get("content-type") or "").startswith("application/json"):
        return "content-type must be application/json"
    try:
        doc = json.loads(body)
    except ValueError as e:
        return f"body is not JSON: {e}"
    allowed = {"model", "max_tokens", "stream", "system", "messages"}
    if set(doc) - allowed:
        return f"unexpected body keys {sorted(set(doc) - allowed)}"
    if doc.get("model") != a.model:
        return f"model must be {a.model}"
    if doc.get("max_tokens") != a.max_tokens or isinstance(doc.get("max_tokens"), bool):
        return f"max_tokens must be {a.max_tokens}"
    if doc.get("stream") is not True:
        return "stream must be true"
    if a.system is None:
        if "system" in doc:
            return "system must be absent"
    elif doc.get("system") != a.system:
        return f"system must be {a.system!r}"
    if doc.get("messages") != [{"role": "user", "content": a.user_text}]:
        return "messages must be one user turn with the text"
    return None


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"
    disable_nagle_algorithm = True

    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("content-length") or 0)
        body = self.rfile.read(length)
        problem = violation(self, body)
        if problem:
            payload = json.dumps(
                {"type": "error", "error": {"type": "invalid_request_error", "message": problem}}
            ).encode()
            self.send_response(400)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        pieces = transcript(ARGS.scenario, json.loads(ARGS.params))
        for piece in chunks(pieces, ARGS.chunking):
            self.wfile.write(piece if isinstance(piece, bytes) else piece.encode("utf-8"))
            self.wfile.flush()
            time.sleep(0.001)

    do_GET = do_PUT = do_DELETE = do_POST


def main():
    global ARGS, EOL
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenario", default="reply")
    parser.add_argument("--params", default='{"deltas": ["ok"], "input": 1, "output": 1}')
    parser.add_argument("--chunking", default="event")
    parser.add_argument("--eol", default="lf")
    parser.add_argument("--expect-version", required=True)
    parser.add_argument("--api-key", default="sk-ant-test")
    parser.add_argument("--model", default="claude-sonnet-5-5")
    parser.add_argument("--max-tokens", type=int, default=1024)
    parser.add_argument("--system", default=None)
    parser.add_argument("--user-text", default="hello there")
    ARGS = parser.parse_args()
    EOL = {"lf": "\n", "crlf": "\r\n"}[ARGS.eol]
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    print(server.server_address[1], flush=True)
    sys.stdout.close()
    server.serve_forever()


main()
