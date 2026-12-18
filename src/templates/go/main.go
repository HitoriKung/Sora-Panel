package main

import (
	"fmt"
	"log"
	"net/http"
	"os"
)

const page = `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>It works</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:17px/1.6 system-ui,sans-serif;background:#f7f5fc;color:#2a1f45}h1{margin:0 0 .3rem}</style><main><h1>Go is running</h1><p>Edit the files of this application, then restart it in the panel.</p></main></html>`

func main() {
	http.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		fmt.Fprint(w, page)
	})
	// The panel chooses the port and passes visitors of your domain on to it.
	log.Println("Ready on port " + os.Getenv("PORT"))
	log.Fatal(http.ListenAndServe("127.0.0.1:"+os.Getenv("PORT"), nil))
}
