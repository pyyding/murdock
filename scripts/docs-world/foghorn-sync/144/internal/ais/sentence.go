// Package ais reads the sentences the AIS radio hears.
package ais

import (
	"fmt"
	"strings"
)

// Payload returns the armoured payload of a !AIVDM sentence, and false for anything else or a wrong checksum.
func Payload(sentence string) (string, bool) {
	if !sound(sentence) {
		return "", false
	}
	fields := strings.Split(sentence, ",")
	if len(fields) != 7 || fields[0] != "!AIVDM" {
		return "", false
	}
	return fields[5], true
}

// sound reports whether the two hex digits after the star are the XOR of what stands between ! and *.
func sound(sentence string) bool {
	body, sum, ok := strings.Cut(strings.TrimPrefix(sentence, "!"), "*")
	if !ok {
		return false
	}
	var x byte
	for i := 0; i < len(body); i++ {
		x ^= body[i]
	}
	return fmt.Sprintf("%02X", x) == strings.TrimSpace(sum)
}
