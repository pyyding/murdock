# foghorn-sync

Keeps the berth board in the harbor master's shed right. It runs on a Raspberry Pi at the dock, hears the boats'
AIS packets and the reed switches in the cleats, writes both to SQLite and draws the board on an e-ink panel.

The cleats run on a solar cell each. A receiver on the serial port sends one line ten times a second, a bit per cleat:
set while the circuit is open, which is while no line pulls on the cleat.

    go test ./...
    GOARCH=arm64 go build -tags pi ./cmd/foghornd
