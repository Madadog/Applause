#!/usr/bin/env python3
"""Serve the built page to this machine: web/serve.py [folder] [port]"""
import sys
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

folder = sys.argv[1] if len(sys.argv) > 1 else "target/page"
port = int(sys.argv[2]) if len(sys.argv) > 2 else 8000
print(f"http://localhost:{port}/")
handler = partial(SimpleHTTPRequestHandler, directory=folder)
ThreadingHTTPServer(("127.0.0.1", port), handler).serve_forever()
