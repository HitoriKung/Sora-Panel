const page = `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>It works</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.6 system-ui,sans-serif;background:#f7f5fc;color:#2a1f45}h1{margin:0 0 .3rem}</style><main><h1>Bun is running</h1><p>Edit the files of this application, then restart it in the panel.</p></main></html>`;

// The panel chooses the port and passes visitors of your domain on to it.
Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.PORT),
  fetch: () => new Response(page, { headers: { "Content-Type": "text/html; charset=utf-8" } }),
});
console.log("Ready on port " + process.env.PORT);
