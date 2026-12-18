const express = require("express");
const app = express();

app.set("trust proxy", "loopback");
app.use(express.json());
app.use(express.static("public"));

app.get("/api/hello", (req, res) => res.json({ message: "Hello from Express" }));

// The panel chooses the port and passes visitors of your domain on to it.
app.listen(process.env.PORT, "127.0.0.1", () => console.log("Ready on port " + process.env.PORT));
