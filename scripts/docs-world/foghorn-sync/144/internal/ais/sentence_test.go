package ais

import "testing"

func TestPayload(t *testing.T) {
	const body = "!AIVDM,1,1,,A,13u?etPv2;0n:dDPwUM1U1Cb069D,0"
	tests := []struct {
		name     string
		sentence string
		want     string
	}{
		{"as sent", body + "*24", "13u?etPv2;0n:dDPwUM1U1Cb069D"},
		{"a wrong checksum", body + "*25", ""},
		{"no checksum", body, ""},
		{"a line end", body + "*24\r\n", "13u?etPv2;0n:dDPwUM1U1Cb069D"},
		// The shed's radio writes its hex digits small. Not done yet.
		{"small hex digits", "!AIVDM,1,1,,A,13u?etPv2;0n:dDPwUM1U1Cb06BD,0*5f", "13u?etPv2;0n:dDPwUM1U1Cb06BD"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if got, _ := Payload(tt.sentence); got != tt.want {
				t.Errorf("got %q, want %q", got, tt.want)
			}
		})
	}
}
