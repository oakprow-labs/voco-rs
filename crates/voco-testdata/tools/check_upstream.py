"""Check pinned clip files byte for byte against an upstream tar archive.

Usage: python3 check_upstream.py URL MODE MEMBER=LOCAL_FILE...

MODE is a tarfile stream mode such as "r|gz" or "r|bz2". The archive is
streamed over HTTPS and never written to disk; each MEMBER's SHA-256 is
compared with LOCAL_FILE's, and the stream stops once every member is seen.
"""

import hashlib
import sys
import tarfile
import time
import urllib.request

url, mode, pairs = sys.argv[1], sys.argv[2], sys.argv[3:]
want = {}
for pair in pairs:
    member, local = pair.split("=", 1)
    with open(local, "rb") as f:
        want[member] = hashlib.sha256(f.read()).hexdigest()
start = time.time()
request = urllib.request.Request(url, headers={"User-Agent": "voco-testdata-check"})
with urllib.request.urlopen(request) as response:
    archive = tarfile.open(fileobj=response, mode=mode)
    for member in archive:
        if member.name in want:
            got = hashlib.sha256(archive.extractfile(member).read()).hexdigest()
            print("MATCH" if got == want[member.name] else "DIFFER", member.name, got, flush=True)
            del want[member.name]
            if not want:
                break
print("missing:", sorted(want), f"{time.time() - start:.0f}s", flush=True)
