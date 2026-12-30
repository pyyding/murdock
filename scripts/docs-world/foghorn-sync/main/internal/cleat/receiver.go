package cleat

import (
	"bufio"
	"fmt"
	"io"
)

// Receiver reads the lines of the cleats' radio receiver: four hex digits and a newline, ten times a second.
type Receiver struct {
	in *bufio.Reader
}

func NewReceiver(r io.Reader) *Receiver {
	return &Receiver{in: bufio.NewReaderSize(r, 64)}
}

// Next waits for the next line. Bit i is set while the circuit of cleat i is open.
func (r *Receiver) Next() (uint16, error) {
	line, err := r.in.ReadSlice('\n')
	if err != nil {
		return 0, err
	}
	if len(line) != 5 {
		return 0, fmt.Errorf("receiver: %q is not four hex digits", line)
	}
	var open uint16
	for _, c := range line[:4] {
		switch {
		case c >= '0' && c <= '9':
			c -= '0'
		case c >= 'a' && c <= 'f':
			c -= 'a' - 10
		default:
			return 0, fmt.Errorf("receiver: %q is not four hex digits", line)
		}
		open = open<<4 | uint16(c)
	}
	return open, nil
}
