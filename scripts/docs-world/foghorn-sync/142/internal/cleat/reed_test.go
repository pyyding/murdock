package cleat

import (
	"bufio"
	_ "embed"
	"fmt"
	"strings"
	"testing"
	"time"
)

// Four minutes of six cleats in an autumn storm, one line for each time a circuit opened or closed.
//
//go:embed testdata/storm.csv
var storm string

const stormTicks = 2400

// replay runs the storm through one Reed and returns when the berth changed.
func replay(t *testing.T, cleat int) []change {
	t.Helper()
	var edges [stormTicks]int8
	lines := bufio.NewScanner(strings.NewReader(storm))
	for lines.Scan() {
		var tick, at int
		var circuit string
		if _, err := fmt.Sscanf(lines.Text(), "%d,%d,%s", &tick, &at, &circuit); err != nil {
			t.Fatalf("storm.csv: %q: %v", lines.Text(), err)
		}
		if at != cleat {
			continue
		}
		edges[tick] = -1
		if circuit == "open" {
			edges[tick] = 1
		}
	}
	var r Reed
	var got []change
	open := true
	for tick, edge := range edges {
		if edge != 0 {
			open = edge == 1
		}
		if state, changed := r.Tick(open); changed {
			got = append(got, change{time.Duration(tick) * Interval, state})
		}
	}
	return got
}

type change struct {
	at    time.Duration
	state State
}

func TestStorm(t *testing.T) {
	tests := []struct {
		name  string
		cleat int
		want  []change
	}{
		{"Luik stays", 1, []change{{0 * Interval, Occupied}}},
		{"Kajakas stays", 2, []change{{0 * Interval, Occupied}}},
		{"Tormilind casts off at 2:18", 3, []change{{0 * Interval, Occupied}, {1517 * Interval, Vacant}}},
		{"Pilvi slack for 9 seconds", 4, []change{{0 * Interval, Occupied}}},
		{"Sõstar comes in at 1:28", 5, []change{{886 * Interval, Occupied}}},
		{"Randi stays", 6, []change{{0 * Interval, Occupied}}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := replay(t, tt.cleat)
			if len(got) != len(tt.want) {
				t.Fatalf("got %v, want %v", got, tt.want)
			}
			for i := range got {
				if got[i] != tt.want[i] {
					t.Errorf("change %d: got %v, want %v", i, got[i], tt.want[i])
				}
			}
		})
	}
}

func TestHold(t *testing.T) {
	tests := []struct {
		name     string
		readings string // c closed, o open, each with how often
		want     State
	}{
		{"nothing tied up", "o600", Vacant},
		{"a line pulls", "o600 c1", Occupied},
		{"a tenth of a second short", "c1 o119", Occupied},
		{"twelve seconds", "c1 o120", Vacant},
		{"one closed reading starts it over", "c1 o119 c1 o119", Occupied},
		{"across the end of the ring", "c500 o120", Vacant},
		{"one short across the end of the ring", "c500 o119", Occupied},
		{"back at once", "c1 o120 c1", Occupied},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			var r Reed
			for _, run := range strings.Fields(tt.readings) {
				var circuit rune
				var times int
				if _, err := fmt.Sscanf(run, "%c%d", &circuit, &times); err != nil {
					t.Fatal(err)
				}
				for range times {
					r.Tick(circuit == 'o')
				}
			}
			if r.state != tt.want {
				t.Errorf("got %v, want %v", r.state, tt.want)
			}
		})
	}
}

func TestTickAllocatesNothing(t *testing.T) {
	var r Reed
	open := false
	if n := testing.AllocsPerRun(1000, func() { r.Tick(open); open = !open }); n != 0 {
		t.Errorf("%v allocations a reading", n)
	}
}

func TestReceiver(t *testing.T) {
	tests := []struct {
		line string
		want uint16
		ok   bool
	}{
		{"0000\n", 0, true},
		{"0a1f\n", 0x0a1f, true},
		{"0A1F\n", 0, false},
		{"1f\n", 0, false},
	}
	for _, tt := range tests {
		got, err := NewReceiver(strings.NewReader(tt.line)).Next()
		if got != tt.want || (err == nil) != tt.ok {
			t.Errorf("%q: got %#x, %v", tt.line, got, err)
		}
	}
}
