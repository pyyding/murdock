package cleat

import (
	"strings"
	"testing"
)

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
