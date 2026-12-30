// Package cleat turns what the reed switches in the dock cleats say into which berths are taken.
package cleat

import "time"

// State is whether a boat lies at a berth.
type State uint8

const (
	Vacant State = iota
	Occupied
)

func (s State) String() string {
	if s == Occupied {
		return "OCCUPIED"
	}
	return "VACANT"
}

const (
	// Hold is how long a circuit must stay open before the boat counts as gone. A ferry's wake slackens a line
	// for two or three seconds.
	Hold = 12 * time.Second
	// Interval is the time between two readings.
	Interval = 100 * time.Millisecond

	holdTicks = uint(Hold / Interval)
	ringTicks = 8 * 64
)

// Reed is one cleat's switch and its last 51 seconds. The zero value is a vacant berth.
type Reed struct {
	ring  [8]uint64 // a bit per reading, set where the circuit was open
	next  uint      // the bit the next reading goes to
	state State
	held  uint32
}

// Tick takes one reading and returns the berth's state, and whether the reading changed it.
// A closed circuit takes the berth at once. An open one frees it after Hold without a closed reading.
func (r *Reed) Tick(open bool) (State, bool) {
	word, bit := r.next/64, uint64(1)<<(r.next%64)
	if open {
		r.ring[word] |= bit
	} else {
		r.ring[word] &^= bit
	}
	r.next = (r.next + 1) % ringTicks

	was := r.state
	if !open {
		if was == Occupied && r.openAt(2) {
			r.held++
		}
		r.state = Occupied
	} else if was == Occupied && r.openFor(holdTicks) {
		r.state = Vacant
	}
	return r.state, r.state != was
}

// Held is how often a line went slack and pulled again within Hold. A switch that is about to fail does so all night.
func (r *Reed) Held() uint32 {
	return r.held
}

// openAt reports whether the reading n ticks back was open; the newest is 1.
func (r *Reed) openAt(n uint) bool {
	at := (r.next + ringTicks - n) % ringTicks
	return r.ring[at/64]>>(at%64)&1 == 1
}

// openFor reports whether each of the last n readings was open.
func (r *Reed) openFor(n uint) bool {
	at := r.next
	for n > 0 {
		if at == 0 {
			at = ringTicks
		}
		used := (at-1)%64 + 1 // bits of this word that are older than at
		take := min(n, used)
		mask := ^uint64(0) >> (64 - take) << (used - take)
		if r.ring[(at-1)/64]&mask != mask {
			return false
		}
		n, at = n-take, at-take
	}
	return true
}

// Ring returns the last 512 readings as they lie in memory, for the log.
func (r *Reed) Ring() [8]uint64 {
	return r.ring
}
