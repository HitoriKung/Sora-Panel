import os

import uvicorn
from fastapi import FastAPI
from fastapi.responses import HTMLResponse

app = FastAPI()

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>It works</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.6 system-ui,sans-serif;background:#f7f5fc;color:#2a1f45}h1{margin:0 0 .3rem}</style><main><h1>FastAPI is running</h1><p>Edit the files of this application, then restart it in the panel.</p></main></html>"""


@app.get("/", response_class=HTMLResponse)
def home():
    return PAGE


@app.get("/api/hello")
def hello():
    return {"message": "Hello from FastAPI"}


if __name__ == "__main__":
    # The panel chooses the port and passes visitors of your domain on to it.
    uvicorn.run(app, host="127.0.0.1", port=int(os.environ["PORT"]), proxy_headers=True)
