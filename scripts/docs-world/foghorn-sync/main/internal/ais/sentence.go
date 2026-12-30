// Package ais reads the sentences the AIS radio hears.
package ais

import "strings"

// Payload returns the armoured payload of a !AIVDM sentence, and false for anything else.
func Payload(sentence string) (string, bool) {
	fields := strings.Split(sentence, ",")
	if len(fields) != 7 || fields[0] != "!AIVDM" {
		return "", false
	}
	return fields[5], true
}
