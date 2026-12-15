package main

import (
	"encoding/json"
	"strings"
)

// traceMessage is one message of an agent trace. The fields inspector and the
// chat screen both find messages through traceMessages, and node identity
// ties a chat block to its fields anchor.
type traceMessage struct {
	node *jsonNode
	role string
	name string
	text string
}

// traceMessages walks traces[] -> nodes[] -> message in document order,
// following every duplicate key. A message is an object whose first string
// "role" is not blank.
func traceMessages(root *jsonNode) []traceMessage {
	var out []traceMessage
	for _, traces := range fieldsNamed(root, "traces") {
		for _, trace := range traces.items {
			for _, nodes := range fieldsNamed(trace, "nodes") {
				for _, node := range nodes.items {
					for _, msg := range fieldsNamed(node, "message") {
						role := strings.Join(strings.Fields(safeText(stringField(msg, "role"))), " ")
						if msg.kind != objectNode || role == "" {
							continue
						}
						name := stringField(msg, "name")
						if name == "" {
							name = stringField(msg, "tool_name")
						}
						out = append(out, traceMessage{node: msg, role: role, name: safeText(name), text: messageText(msg)})
					}
				}
			}
		}
	}
	return out
}

func fieldsNamed(n *jsonNode, key string) []*jsonNode {
	var out []*jsonNode
	for _, f := range n.fields {
		if f.key == key {
			out = append(out, f.value)
		}
	}
	return out
}

// stringField returns the first string value under key, skipping
// non-string duplicates.
func stringField(n *jsonNode, key string) string {
	for _, f := range n.fields {
		if f.key == key && f.value.kind == stringNode {
			return f.value.text
		}
	}
	return ""
}

// messageText is the readable body of a message: its content (a string or
// the text of content parts) followed by one line per tool call.
func messageText(msg *jsonNode) string {
	var parts []string
	for _, content := range fieldsNamed(msg, "content") {
		switch content.kind {
		case stringNode:
			parts = append(parts, content.text)
		case arrayNode:
			for _, item := range content.items {
				if item.kind == stringNode {
					parts = append(parts, item.text)
				} else if text := stringField(item, "text"); text != "" {
					parts = append(parts, text)
				}
			}
		}
	}
	for _, calls := range fieldsNamed(msg, "tool_calls") {
		for _, call := range calls.items {
			fn := call
			if f := fieldsNamed(call, "function"); len(f) > 0 && f[0].kind == objectNode {
				fn = f[0]
			}
			args := stringField(fn, "arguments")
			if args == "" {
				if a := fieldsNamed(fn, "arguments"); len(a) > 0 {
					args = compactJSON(a[0])
				}
			}
			parts = append(parts, "→ "+stringField(fn, "name")+"("+args+")")
		}
	}
	return strings.Join(parts, "\n")
}

func compactJSON(n *jsonNode) string {
	var b strings.Builder
	var walk func(n *jsonNode)
	walk = func(n *jsonNode) {
		switch n.kind {
		case objectNode:
			b.WriteByte('{')
			for i, f := range n.fields {
				if i > 0 {
					b.WriteByte(',')
				}
				key, _ := json.Marshal(f.key)
				b.Write(key)
				b.WriteByte(':')
				walk(f.value)
			}
			b.WriteByte('}')
		case arrayNode:
			b.WriteByte('[')
			for i, item := range n.items {
				if i > 0 {
					b.WriteByte(',')
				}
				walk(item)
			}
			b.WriteByte(']')
		case stringNode:
			text, _ := json.Marshal(n.text)
			b.Write(text)
		default:
			b.WriteString(n.text)
		}
	}
	walk(n)
	return b.String()
}

// roleShare is one run of same-role messages in a role strip, sized by
// its share of the conversation's text.
type roleShare struct {
	role  string
	share float64
}

func roleShares(msgs []traceMessage) []roleShare {
	total := 0
	for _, msg := range msgs {
		total += len(msg.text) + 1
	}
	var out []roleShare
	for _, msg := range msgs {
		share := float64(len(msg.text)+1) / float64(total)
		if n := len(out); n > 0 && out[n-1].role == msg.role {
			out[n-1].share += share
			continue
		}
		out = append(out, roleShare{msg.role, share})
	}
	return out
}
