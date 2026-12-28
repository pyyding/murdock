const express = require("express");
const router = express.Router();

router.get("/api/entry-page", async (request, response) => {
    response.json({});
});

router.all("/api/push/:pushToken", async (request, response) => {
    await Monitor.sendStats(io, 1);
});

router.post("/api/badge/:id", cache("5 minutes"), badgeHandler);

router.route("/api/users").get(listUsers);

const map = new Map();
map.get("not-a-route");

io.on("connection", (socket) => {
    socket.on("addMonitor", async (monitor, callback) => {});
});

client.on("message", () => {});
