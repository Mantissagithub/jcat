package main

// screen is what the body shows. The zero value is the records list beside
// the fields inspector, so a bare model literal opens on today's layout.
type screen uint8

const (
	fieldsScreen screen = iota
	rawScreen
)
