// Package board draws the berths on the e-ink panel in the harbor master's shed.
package board

import (
	"fmt"
	"io"

	"foghorn-sync/internal/cleat"
)

// Berths is how many rows the panel has room for.
const Berths = 12

// Board is what the panel shows.
type Board struct {
	panel io.Writer
	rows  [Berths]cleat.State
}

func New(panel io.Writer) *Board {
	return &Board{panel: panel}
}

// Set changes one berth and draws the panel again.
func (b *Board) Set(berth int, s cleat.State) error {
	b.rows[berth] = s
	return b.draw()
}

// draw sends every row, and the panel flashes black once before it shows them.
func (b *Board) draw() error {
	for i, s := range b.rows {
		if _, err := fmt.Fprintf(b.panel, "ROW %02d %s\n", i+1, s); err != nil {
			return err
		}
	}
	_, err := io.WriteString(b.panel, "FULL\n")
	return err
}
