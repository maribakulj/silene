"""front.py PORT PATH=PORT…: one address for services that have one each. The
first path that fits is taken off, as a web server does."""

import http.server
import sys
import urllib.error
import urllib.request

PATHS = [p.split("=") for p in sys.argv[2:]]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


ASK = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


class Front(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path, port = next((p, to) for p, to in PATHS if self.path.startswith(p))
        rest = self.path[len(path.rstrip("/")):]
        url = f"http://127.0.0.1:{port}{rest if rest.startswith('/') else '/' + rest}"
        try:
            answer = ASK.open(urllib.request.Request(url, headers={"Host": self.headers["Host"]}), timeout=60)
        except urllib.error.HTTPError as error:
            answer = error
        body = answer.read()
        self.send_response(answer.status)
        for name, value in answer.headers.items():
            if name.lower() not in ("content-length", "transfer-encoding", "connection"):
                self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Front).serve_forever()
