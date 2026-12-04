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


# NEXO_STUB_PAGE=glass: the glass test's page. Same title protocol as the real island (hub-buddy/web/nexo.html):
# "Nexo|<w>|<h incl. the 10 px gap>|<radius>", reported every frame while it changes size. A capsule with the real
# glass tint (light enough that the blur behind it can be measured), the dense fallback when the app says there is no
# blur, and a report of what the app told it (GET /backdrop?<word>, written to NEXO_STUB_LOG). After 9 s it grows to
# the open panel (620 x 390, radius 30) the way the real page does.
GLASS = b"""<!doctype html><html><head><meta charset="utf-8"><title>Nexo|280|74|32</title>
<style>html,body{margin:0;background:transparent;overflow:hidden}
#i{position:absolute;top:10px;left:50%;transform:translateX(-50%);width:280px;height:64px;border-radius:32px;box-sizing:border-box;
   background:rgba(24,27,34,.30);border:1px solid rgba(255,255,255,.20);transition:width .6s ease,height .6s ease,border-radius .6s ease}
:root:not([data-backdrop=blur]) #i{background:rgba(28,30,36,.94)}
body.open #i{width:620px;height:390px;border-radius:30px}</style></head><body><div id="i"></div>
<script>
new MutationObserver(() => fetch("/backdrop?" + document.documentElement.dataset.backdrop)).observe(document.documentElement, {attributes: true});
const i = document.getElementById("i");
function report() { const r = i.getBoundingClientRect(); document.title = `Nexo|${Math.ceil(r.width)}|${Math.ceil(r.height) + 10}|${Math.round(parseFloat(getComputedStyle(i).borderTopLeftRadius))}`; }
setTimeout(() => { document.body.classList.add("open"); const end = performance.now() + 700;
  const step = () => { report(); if (performance.now() < end) requestAnimationFrame(step); }; requestAnimationFrame(step); }, 9000);
</script></body></html>"""


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path.startswith("/backdrop?") and os.environ.get("NEXO_STUB_LOG"):
            with open(os.environ["NEXO_STUB_LOG"], "a", encoding="utf-8") as f:
                f.write("backdrop " + self.path.split("?", 1)[1] + "\n")
        body = GLASS if os.environ.get("NEXO_STUB_PAGE") == "glass" else PAGE
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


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
