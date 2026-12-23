"""Calls libvoco_capi through ctypes, as a caller that shares no code with the
Rust tests. Usage: ctypes_peer.py <lib> <expected_events.jsonl> <voco.h> <consts>.

Every declaration, constant and expected value here is written by hand from
voco.h and the hand-written expected_events.jsonl."""

import ctypes
import json
import re
import sys
from ctypes import (POINTER, byref, c_char, c_float, c_int32, c_size_t,
                    c_uint32, c_uint64, c_void_p)

lib_path, expected_path, header_path, rust_consts = sys.argv[1:5]
lib = ctypes.CDLL(lib_path)
header = open(header_path, encoding="utf-8").read()
failures = []


def check(cond, what):
    if not cond:
        failures.append(what)


def eq(actual, expected, what):
    if actual != expected:
        failures.append("%s: got %r, expected %r" % (what, actual, expected))


# --- declarations, written by hand from voco.h ---------------------------

class Options(ctypes.Structure):
    _fields_ = [("size", c_uint32), ("flags", c_uint32)]


class BigOptions(ctypes.Structure):
    _fields_ = [("size", c_uint32), ("flags", c_uint32), ("later", c_uint32)]


SESSION = c_void_p
SIZE = type("size_t", (c_size_t,), {})
DECLS = {
    "voco_abi_version": (c_uint32, []),
    "voco_session_new_scripted": (c_int32, [POINTER(Options), POINTER(SESSION)]),
    "voco_session_free": (None, [SESSION]),
    "voco_session_feed_audio": (c_int32, [SESSION, POINTER(c_float), SIZE, c_uint32]),
    "voco_session_finish_input": (c_int32, [SESSION]),
    "voco_session_cancel": (c_int32, [SESSION]),
    "voco_session_next_event": (c_int32, [SESSION, POINTER(c_char), SIZE, POINTER(SIZE)]),
    "voco_session_read_audio": (c_int32, [SESSION, c_uint64, POINTER(c_float), SIZE, POINTER(SIZE)]),
    "voco_last_error": (POINTER(c_char), [SESSION]),
}
for name, (res, args) in DECLS.items():
    fn = getattr(lib, name)
    fn.restype = res
    fn.argtypes = args

C_TEXT = {c_uint32: "uint32_t", c_int32: "int32_t", SIZE: "size_t",
          c_uint64: "uint64_t", c_float: "float", c_char: "char"}


def c_text(t):
    """The header's spelling of a declared ctypes type, without spaces or const."""
    if t is None:
        return "void"
    if t is SESSION:
        return "voco_session*"
    if t in C_TEXT:
        return C_TEXT[t]
    if t == POINTER(SESSION):
        return "voco_session**"
    if t == POINTER(Options):
        return "voco_session_options*"
    return C_TEXT[t._type_] + "*"


def header_type(text, has_name):
    """Normalise one C type from voco.h, dropping const and the parameter name."""
    words = text.replace("*", " * ").replace("const", " ").split()
    if has_name and words and words[-1] != "*" and len(words) > 1:
        words = words[:-1]
    return "".join(words)


# --- header and declarations must agree ----------------------------------

stripped = re.sub(r"/\*.*?\*/", "", header, flags=re.S)
protos = {}
for m in re.finditer(r"([A-Za-z_][\w \t*]*?)\b(voco_\w+)\s*\(([^)]*)\)\s*;", stripped):
    raw = m.group(3).strip()
    params = [] if raw == "void" else [header_type(p, True) for p in raw.split(",")]
    protos[m.group(2)] = (header_type(m.group(1), False), params)

eq(sorted(protos), sorted(DECLS), "functions in voco.h vs declared in the script")
for name, (ret, params) in protos.items():
    if name in DECLS:
        res, args = DECLS[name]
        eq(ret, "char*" if res == POINTER(c_char) else c_text(res), name + " return type")
        eq(params, [c_text(a) for a in args], name + " parameter types")

struct = re.search(r"typedef struct voco_session_options \{(.*?)\} voco_session_options;",
                   stripped, flags=re.S)
fields = re.findall(r"(\w+)\s+(\w+);", struct.group(1))
eq(fields, [("uint32_t", "size"), ("uint32_t", "flags")], "options fields in voco.h")
eq([f[0] for f in Options._fields_], [f[1] for f in fields], "options field order")
eq(ctypes.sizeof(Options), 8, "sizeof(voco_session_options), worked by hand: 2 x 4 bytes")

# --- constants -------------------------------------------------------------

HAND = {"VOCO_OK": 0, "VOCO_NO_EVENT": 1, "VOCO_ERR_INVALID_ARG": -1,
        "VOCO_ERR_BUFFER_TOO_SMALL": -2, "VOCO_ERR_BAD_STATE": -3,
        "VOCO_ERR_BACKEND": -4, "VOCO_ERR_PANIC": -5}
parsed = {}
for name, value in re.findall(r"#define\s+(VOCO_\w+)\s+(\(?-?\d+u?\)?)", stripped):
    parsed[name] = int(value.strip("()").rstrip("u"))
abi_version = parsed.pop("VOCO_ABI_VERSION", None)
eq(abi_version, 1, "VOCO_ABI_VERSION in voco.h")
eq(parsed, HAND, "return codes in voco.h vs the hand-written table")
from_rust = {k: int(v) for k, v in (kv.split("=") for kv in rust_consts.split(","))}
eq(from_rust, dict(HAND, VOCO_ABI_VERSION=1), "constants exported by the Rust crate")
OK, NO_EVENT = HAND["VOCO_OK"], HAND["VOCO_NO_EVENT"]
INVALID, SMALL, BAD_STATE = (HAND["VOCO_ERR_INVALID_ARG"],
                             HAND["VOCO_ERR_BUFFER_TOO_SMALL"], HAND["VOCO_ERR_BAD_STATE"])

eq(lib.voco_abi_version(), 1, "voco_abi_version()")

# --- helpers ---------------------------------------------------------------

expected = [json.loads(l) for l in open(expected_path, encoding="utf-8") if l.strip()]
REQUIRED_TOP = {"v", "stage", "turn_id", "seq", "kind"}


def last_error(session):
    p = lib.voco_last_error(session)
    check(bool(p), "voco_last_error returned NULL")
    return ctypes.cast(p, ctypes.c_char_p).value.decode("utf-8") if p else None


def new_session(options=None):
    out = SESSION()
    code = lib.voco_session_new_scripted(options, byref(out))
    eq(code, OK, "new_scripted")
    check(bool(out), "new_scripted gave a NULL session")
    return out


def feed(session, n, rate=16000, samples=None):
    arr = (c_float * n)(*(samples if samples is not None else [0.0] * n))
    return lib.voco_session_feed_audio(session, arr if n else None, n, rate)


def run_input(session):
    for _ in range(3):
        eq(feed(session, 160), OK, "feed 160")
    eq(lib.voco_session_finish_input(session), OK, "finish_input")


def next_event(session, cap, null_buf=False, null_len=False):
    buf = None if null_buf else ctypes.create_string_buffer(max(cap, 1))
    n = SIZE(99)
    code = lib.voco_session_next_event(session, buf, cap, None if null_len else byref(n))
    text = buf.value if (buf is not None and code == OK) else None
    return code, text, n.value


def drain(session):
    lines = []
    while True:
        code, text, _ = next_event(session, 4096)
        if code == NO_EVENT:
            return lines
        eq(code, OK, "drain code")
        lines.append(text)


def diff(actual, want, path="$"):
    if isinstance(want, dict) and isinstance(actual, dict):
        out = []
        for k in sorted(set(want) | set(actual)):
            if k not in actual:
                out.append("%s.%s missing" % (path, k))
            elif k not in want:
                out.append("%s.%s unexpected" % (path, k))
            else:
                out += diff(actual[k], want[k], "%s.%s" % (path, k))
        return out
    if isinstance(want, list) and isinstance(actual, list) and len(want) == len(actual):
        return [d for i, (a, w) in enumerate(zip(actual, want)) for d in diff(a, w, "%s[%d]" % (path, i))]
    same = type(actual) is type(want) and actual == want
    return [] if same else ["%s: got %r, expected %r" % (path, actual, want)]


def check_log(lines, label):
    eq(len(lines), len(expected), label + " event count")
    last_seq = {}
    for i, (raw, want) in enumerate(zip(lines, expected)):
        try:
            got = json.loads(raw.decode("utf-8"))
        except ValueError as e:
            failures.append("%s line %d is not JSON: %s" % (label, i, e))
            continue
        check(REQUIRED_TOP <= set(got), "%s line %d lacks v1 keys" % (label, i))
        for d in diff(got, want):
            failures.append("%s line %d %s" % (label, i, d))
        key = (got.get("turn_id"), got.get("stage"))
        check(got.get("seq", -1) > last_seq.get(key, -1), "%s line %d seq not increasing" % (label, i))
        last_seq[key] = got.get("seq", -1)


# --- scripted conversation -------------------------------------------------

s = new_session()
run_input(s)
code, _, need = next_event(s, 0, null_buf=True)
eq(code, SMALL, "probe with NULL buf and cap 0")
check(need > 0, "probe length")
eq(next_event(s, 0, null_buf=True, null_len=True)[0], SMALL, "probe with NULL len")
eq(next_event(s, need)[0:1], (SMALL,), "cap == needed_len is one short of the NUL")
eq(next_event(s, need)[2], need, "*len on too small")
eq(next_event(s, 5, null_buf=True)[0], INVALID, "NULL buf with cap > 0")
eq(last_error(s), "buf is null", "message for NULL buf")
code, text, n = next_event(s, need + 1)
eq((code, n, len(text or b"")), (OK, need, need), "cap == needed_len + 1 succeeds")
check_first = diff(json.loads(text), expected[0]) if text else ["no text"]
check(not check_first, "first event: %s" % check_first)
lines = [text]
rest = drain(s)
check_log(lines + rest, "scripted log")
for _ in range(3):
    eq(next_event(s, 4096), (NO_EVENT, None, 99), "drained log gives NO_EVENT and leaves *len")

# a roomy buffer
s2 = new_session()
run_input(s2)
code, text, n = next_event(s2, need + 50)
eq((code, n), (OK, need), "cap == needed_len + 50")
check_log([text] + drain(s2), "second log")

# audio
audio_event = [e for e in expected if e["kind"]["type"] == "audio" and e["stage"] == "tts"][0]
aid, count = audio_event["kind"]["audio"]["id"], audio_event["kind"]["audio"]["samples"]
SENT = 7.5


def read(session, ident, cap, null_out=False, null_len=False):
    buf = (c_float * max(cap, 1))(*([SENT] * max(cap, 1)))
    n = SIZE(99)
    code = lib.voco_session_read_audio(session, ident, None if null_out else buf, cap,
                                       None if null_len else byref(n))
    return code, list(buf)[:cap], n.value


code, vals, n = read(s, aid, count)
eq((code, n), (OK, count), "read_audio exact capacity")
eq(vals, [0.0] * count, "scripted audio samples, worked by hand: silence")
code, vals, n = read(s, aid, count - 1)
eq((code, n), (SMALL, count), "read_audio one float short")
eq(vals, [SENT] * (count - 1), "short read writes nothing")
code, vals, n = read(s, aid, count + 1)
eq((code, n, vals[:count], vals[count]), (OK, count, [0.0] * count, SENT), "spare float untouched")
eq(read(s, aid, 0, null_out=True)[::2], (SMALL, count), "probe audio size")
eq(read(s, aid, count, null_len=True)[0], OK, "read_audio with NULL len")
eq(read(s, aid, 4, null_out=True)[0], INVALID, "NULL out with cap > 0")
for bad in (aid + 1, 2 ** 64 - 1):
    code, vals, n = read(s, bad, count)
    eq((code, n, vals[:2]), (INVALID, 99, [SENT, SENT]), "unknown audio id %d" % bad)
eq(last_error(s), "no audio with that id", "message for unknown audio id")

for sess in (s, s2):
    lib.voco_session_free(sess)

# --- feed_audio -------------------------------------------------------------

f = new_session()
eq(feed(f, 0), OK, "feed n=0")
eq(feed(f, 1), OK, "feed n=1")
eq(feed(f, 160), OK, "feed n=160")
eq(feed(f, 160, rate=1), OK, "feed at rate 1: the scripted session has no unsupported rate")
eq(feed(f, 4, samples=[float("nan"), float("inf"), float("-inf"), 0.0]), OK,
   "NaN and inf samples are copied, not checked: the scripted conversation ignores input")
eq(feed(f, 160, rate=0), INVALID, "feed rate 0")
eq(last_error(f), "bad samples or sample_rate", "message for rate 0")
eq(feed(f, 0, rate=0), INVALID, "feed n=0 and rate 0")
eq(lib.voco_session_feed_audio(f, None, 3, 16000), INVALID, "NULL samples with n=3")
eq(lib.voco_session_feed_audio(f, None, 0, 16000), OK, "NULL samples with n=0")
eq(lib.voco_session_finish_input(f), OK, "finish after odd input")
eq(feed(f, 1), BAD_STATE, "feed after finish")
eq(last_error(f), "input already finished", "message for BAD_STATE")
eq(lib.voco_session_finish_input(f), BAD_STATE, "finish twice")
check_log(drain(f), "log after odd input")
lib.voco_session_free(f)

# --- options -----------------------------------------------------------------

for label, opts, want in [
        ("size 8 flags 0", Options(8, 0), OK),
        ("size 4", Options(4, 0), INVALID),
        ("size 0", Options(0, 0), INVALID),
        ("size 8 flags 1", Options(8, 1), INVALID),
        ("larger caller struct", BigOptions(12, 0, 77), OK)]:
    out = SESSION()
    code = lib.voco_session_new_scripted(ctypes.cast(byref(opts), POINTER(Options)), byref(out))
    eq(code, want, "options: " + label)
    check(bool(out) == (want == OK), "options %s: out pointer" % label)
    if out:
        lib.voco_session_free(out)
eq(last_error(None), "options.flags must be 0", "thread error after the last refused options")
eq(lib.voco_session_new_scripted(None, None), INVALID, "new_scripted with out NULL")
eq(last_error(None), "out is null", "message for out NULL")
out = SESSION(12345)
lib.voco_session_new_scripted(ctypes.cast(byref(Options(4, 0)), POINTER(Options)), byref(out))
check(not out, "*out is NULL on error")

# --- NULL sessions -----------------------------------------------------------

lib.voco_session_free(None)
lib.voco_session_free(None)
calls = {
    "feed": lambda: lib.voco_session_feed_audio(None, None, 0, 16000),
    "finish": lambda: lib.voco_session_finish_input(None),
    "cancel": lambda: lib.voco_session_cancel(None),
    "next_event": lambda: lib.voco_session_next_event(None, None, 0, None),
    "read_audio": lambda: lib.voco_session_read_audio(None, 0, None, 0, None),
}
for name, call in calls.items():
    eq(call(), INVALID, "NULL session: " + name)
    eq(last_error(None), "session is null", "thread error after NULL session: " + name)

# --- cancel ------------------------------------------------------------------

c = new_session()
eq(lib.voco_session_cancel(c), OK, "cancel before any input")
eq(lib.voco_session_cancel(c), OK, "cancel is idempotent")
eq(feed(c, 160), OK, "feed after early cancel")
eq(lib.voco_session_finish_input(c), OK, "finish after early cancel")
eq(drain(c), [], "no events after early cancel")
lib.voco_session_free(c)

c = new_session()
run_input(c)
eq(lib.voco_session_cancel(c), OK, "cancel after finish")
eq(drain(c), [], "queue dropped by cancel")
eq(read(c, aid, count)[0], INVALID, "audio dropped by cancel")
eq(feed(c, 1), BAD_STATE, "feed after cancel after finish")
eq(lib.voco_session_finish_input(c), BAD_STATE, "finish after cancel after finish")
lib.voco_session_free(c)

# --- error messages, one per reachable code ------------------------------------

e = new_session()
eq(lib.voco_session_next_event(e, None, 0, None), NO_EVENT, "NO_EVENT with nothing queued")
eq(last_error(e), "", "a session starts with an empty message")
check(feed(e, 1, rate=0) == INVALID and last_error(e) == "bad samples or sample_rate", "INVALID_ARG text")
run_input(e)
check(next_event(e, 1)[0] == SMALL and last_error(e) == "buffer too small for event", "TOO_SMALL text")
check(read(e, aid, 1)[0] == SMALL and last_error(e) == "buffer too small for audio", "TOO_SMALL audio text")
check(feed(e, 1) == BAD_STATE and last_error(e) == "input already finished", "BAD_STATE text")
lib.voco_session_free(e)

# --- two sessions interleaved ----------------------------------------------------

a, b = new_session(), new_session()
run_input(a)
run_input(b)
got_a, got_b = [], []
for i in range(len(expected)):
    if i < 3:
        got_a.append(next_event(a, 4096)[1])
    if i == 2:
        eq(lib.voco_session_cancel(a), OK, "cancel one of two sessions")
        eq(drain(a), [], "cancelled session has nothing queued")
    got_b.append(next_event(b, 4096)[1])
check(len(got_a) == 3, "cancelled session stops yielding events")
check_log(got_b + drain(b), "interleaved session b")
eq(read(b, aid, count)[0], OK, "b's audio survives a's cancel")
lib.voco_session_free(a)
lib.voco_session_free(b)

if failures:
    sys.stderr.write("%d failure(s):\n  %s\n" % (len(failures), "\n  ".join(failures)))
    sys.exit(1)
print("ok")
