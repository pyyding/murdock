// Command foghornd keeps the berth board in the harbor master's shed right.
package main

import (
	"flag"
	"log"
	"os"
	"time"

	"foghorn-sync/internal/board"
	"foghorn-sync/internal/cleat"
	"foghorn-sync/internal/store"
)

func main() {
	receiver := flag.String("receiver", "/dev/ttyAMA0", "serial port of the cleats' receiver")
	panel := flag.String("panel", "/dev/ttyUSB0", "serial port of the e-ink panel")
	path := flag.String("db", "/var/lib/foghorn/berths.db", "SQLite file")
	flag.Parse()
	if err := run(*receiver, *panel, *path); err != nil {
		log.Fatal(err)
	}
}

func run(receiver, panel, path string) error {
	in, err := os.Open(receiver)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(panel, os.O_WRONLY, 0)
	if err != nil {
		return err
	}
	defer out.Close()
	berths, err := store.Open(path)
	if err != nil {
		return err
	}
	defer berths.Close()

	var reeds [board.Berths]cleat.Reed
	shed := board.New(out)
	readings := cleat.NewReceiver(in)
	report := time.Now().Add(24 * time.Hour)
	for {
		if time.Now().After(report) {
			for i := range reeds {
				log.Printf("berth %d: %d slack lines held since start", i+1, reeds[i].Held())
			}
			report = report.Add(24 * time.Hour)
		}
		open, err := readings.Next()
		if err != nil {
			return err
		}
		for i := range reeds {
			state, changed := reeds[i].Tick(open>>i&1 == 1)
			if !changed {
				continue
			}
			if state == cleat.Vacant {
				log.Printf("berth %d vacated after %s open, ring %016x", i+1, cleat.Hold, reeds[i].Ring())
			}
			if err := shed.Set(i, state); err != nil {
				return err
			}
			if err := berths.Record(time.Now(), i+1, state); err != nil {
				return err
			}
		}
	}
}
