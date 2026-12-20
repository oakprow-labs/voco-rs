"""A stdlib-only reference peer for the OpenAI-compatible streaming middle.

It is written from the public Chat Completions pages, restated here in our own
words, and shares no code with the middle:
  https://platform.openai.com/docs/api-reference/chat/create
  https://platform.openai.com/docs/api-reference/chat-streaming

Request: POST /v1/chat/completions with an Authorization: Bearer header and a
JSON body of model, messages (a system turn first when one is set, then the
user turn), stream true and stream_options.include_usage true. The peer answers
400 naming the first rule the request breaks.

Response: server-sent events holding only `data:` lines. The first chunk
carries a role delta with empty content, then chunks carry
choices[0].delta.content, then a chunk with finish_reason and an empty delta,
then (with include_usage) a chunk with empty choices and a usage object of
prompt_tokens, completion_tokens and total_tokens, then `data: [DONE]`. Lines
starting with `:` are comments. A mid-stream failure arrives as a chunk with an
`error` object.

It prints its port on the first stdout line, then serves until killed.
"""

import argparse
import http.server
import json
import sys
import time

ARGS = None
EOL = "\n"


def data(obj):
    return f"data: {json.dumps(obj, ensure_ascii=False)}{EOL}{EOL}"


def chunk(delta, finish=None, usage=None):
    obj = {
        "id": "chatcmpl-1",
        "object": "chat.completion.chunk",
        "created": 1,
        "model": ARGS.model,
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
    }
    if usage is not None:
        obj["usage"] = usage
    return data(obj)


def usage_obj(prompt, completion):
    return {"prompt_tokens": prompt, "completion_tokens": completion, "total_tokens": prompt + completion}


def reply(params, tail=True):
    pieces = [chunk({"role": "assistant", "content": ""})]
    comment = [f": keepalive{EOL}{EOL}", EOL] if params.get("keepalive") else []
    pieces += comment
    for text in params["deltas"]:
        pieces.append(chunk({"content": text}))
        pieces += comment
    if tail:
        mode = params.get("usage", "separate")
        if mode == "with_finish":
            pieces.append(chunk({}, finish="stop", usage=usage_obj(params["input"], params["output"])))
        else:
            pieces.append(chunk({}, finish="stop"))
            if mode == "separate":
                pieces.append(
                    data(
                        {
                            "id": "chatcmpl-1",
                            "object": "chat.completion.chunk",
                            "created": 1,
                            "model": ARGS.model,
                            "choices": [],
                            "usage": usage_obj(params["input"], params["output"]),
                        }
                    )
                )
        pieces.append(f"data: [DONE]{EOL}{EOL}")
    return pieces


def error_chunk():
    return data({"error": {"message": "The server had an error", "type": "server_error"}})


def big_line(params):
    prefix = 'data: {"id": "chatcmpl-1", "choices": [{"index": 0, "delta": {"content": "'
    suffix = '"}}]}'
    line = prefix + "x" * (params["line_len"] - len(prefix) - len(suffix)) + suffix
    assert len(line) == params["line_len"]
    return [f"{line}{EOL}{EOL}", f"data: [DONE]{EOL}{EOL}"]


def transcript(scenario, params):
    if scenario == "reply":
        return reply(params)
    if scenario == "error":
        return reply(params, tail=False) + [error_chunk()]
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
    if handler.path != "/v1/chat/completions":
        return f"path must be /v1/chat/completions, got {handler.path}"
    if handler.headers.get("authorization") != f"Bearer {a.api_key}":
        return "authorization header must be Bearer with the key"
    if not (handler.headers.get("content-type") or "").startswith("application/json"):
        return "content-type must be application/json"
    try:
        doc = json.loads(body)
    except ValueError as e:
        return f"body is not JSON: {e}"
    allowed = {"model", "messages", "stream", "stream_options"}
    if set(doc) - allowed:
        return f"unexpected body keys {sorted(set(doc) - allowed)}"
    if doc.get("model") != a.model:
        return f"model must be {a.model}"
    if doc.get("stream") is not True:
        return "stream must be true"
    if doc.get("stream_options") != {"include_usage": True}:
        return "stream_options must be include_usage true"
    wanted = [{"role": "user", "content": a.user_text}]
    if a.system is not None:
        wanted.insert(0, {"role": "system", "content": a.system})
    if doc.get("messages") != wanted:
        return "messages must be the system turn (when set) then the user turn"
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
            payload = json.dumps({"error": {"message": problem, "type": "invalid_request_error"}}).encode()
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
    parser.add_argument("--api-key", default="sk-test")
    parser.add_argument("--model", default="gpt-test")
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
