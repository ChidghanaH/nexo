"""Stand-in for the vault's brain, for the build's visual test only: serves one test page (a black 150x38 pill at the
top centre on a transparent page) and speaks the same protocol as the real nexo_server.py. After 2 s the page
reports a bigger island (300x200, like opening the panel) in its title, so the test can check the app received it
(that is what decides where clicks are taken)."""
import http.server
import json
import os
import secrets
import sys
import threading

PAGE = b"""<!doctype html><html><head><meta charset="utf-8"><title>Nexo|150|38</title>
<style>html,body{margin:0;background:transparent;overflow:hidden}
#pill{position:absolute;top:0;left:50%;transform:translateX(-50%);width:150px;height:38px;background:#000;border-radius:0 0 18px 18px}</style>
</head><body><div id="pill"></div>
<script>setTimeout(() => { document.title = "Nexo|300|200"; }, 2000);</script></body></html>"""


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(PAGE)))
        self.end_headers()
        self.wfile.write(PAGE)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
print(json.dumps({"port": server.server_address[1], "token": secrets.token_urlsafe(8)}), flush=True)
if os.environ.get("NEXO_STUB_OPEN_APP"):  # the build test for the full window: ask for it like the island's button does
    threading.Timer(3, lambda: print("open_app", flush=True)).start()
try:
    while sys.stdin.read(1024):
        pass
except OSError:
    pass
