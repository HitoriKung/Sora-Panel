from flask import Flask, jsonify
from werkzeug.middleware.proxy_fix import ProxyFix

app = Flask(__name__)
app.wsgi_app = ProxyFix(app.wsgi_app, x_for=1, x_proto=1, x_host=1)

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>It works</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.6 system-ui,sans-serif;background:#f7f5fc;color:#2a1f45}h1{margin:0 0 .3rem}</style><main><h1>Flask is running</h1><p>Edit the files of this application, then restart it in the panel.</p></main></html>"""


@app.get("/")
def home():
    return PAGE


@app.get("/api/hello")
def hello():
    return jsonify(message="Hello from Flask")
