import http.server
import os
import re
import sys
import threading

ROOT = sys.argv[1]
LOG = []
LOCK = threading.Lock()


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def reply(self, status, body=b"", headers=()):
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def redirect(self, status, target):
        self.reply(status, headers=[("Location", target)])

    def serve_file(self, name):
        path = os.path.join(ROOT, os.path.basename(name))
        if not os.path.isfile(path):
            return self.reply(404)
        with open(path, "rb") as f:
            data = f.read()
        match = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
        if match and int(match.group(1)) < len(data):
            start = int(match.group(1))
            end = min(int(match.group(2)), len(data) - 1)
            return self.reply(
                206,
                data[start : end + 1],
                [("Content-Range", f"bytes {start}-{end}/{len(data)}")],
            )
        self.reply(200, data)

    def do_GET(self):
        with LOCK:
            LOG.append(f"{self.path} {self.headers.get('Range', '-')}")
        if self.path == "/_log":
            with LOCK:
                return self.reply(200, "\n".join(LOG).encode())
        if m := re.fullmatch(r"/files/([^/]+)", self.path):
            return self.serve_file(m.group(1))
        if m := re.fullmatch(r"/moved/(301|302)/([^/]+)", self.path):
            return self.redirect(int(m.group(1)), f"/files/{m.group(2)}")
        if m := re.fullmatch(r"/chain/(\d+)/([^/]+)", self.path):
            left = int(m.group(1))
            target = f"/chain/{left - 1}/{m.group(2)}" if left else f"/files/{m.group(2)}"
            return self.redirect(302, target)
        if self.path == "/loop":
            return self.redirect(302, "/loop")
        self.reply(404)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
print(server.server_address[1], flush=True)
server.serve_forever()
