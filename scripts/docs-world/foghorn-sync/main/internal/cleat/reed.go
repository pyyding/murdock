// Package cleat turns what the reed switches in the dock cleats say into which berths are taken.
package cleat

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

// Reed is one cleat's switch. The zero value is a vacant berth.
type Reed struct {
	state State
}

// Tick takes one reading and returns the berth's state, and whether the reading changed it.
func (r *Reed) Tick(open bool) (State, bool) {
	was := r.state
	r.state = Occupied
	if open {
		r.state = Vacant
	}
	return r.state, r.state != was
}
