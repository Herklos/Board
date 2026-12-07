"""Serve release fixtures and a loopback daemon probe on an ephemeral port."""

import http.server
from pathlib import Path
import re
import sys


class Releases(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/":
            self.send_response(200)
            self.end_headers()
            return
        match = re.fullmatch(r"/releases/latest/download/([^/]+)", self.path)
        if match:
            version = (Path(self.directory) / "latest").read_text().strip()
            self.send_response(302)
            self.send_header("Location", f"/releases/download/v{version}/{match[1]}")
            self.end_headers()
            return
        super().do_GET()

    def log_message(self, _format, *_args):
        pass


root, address_file = sys.argv[1:]
with http.server.ThreadingHTTPServer(
    ("127.0.0.1", 0), lambda *args: Releases(*args, directory=root)
) as server:
    Path(address_file).write_text(f"http://127.0.0.1:{server.server_port}\n")
    server.serve_forever()
