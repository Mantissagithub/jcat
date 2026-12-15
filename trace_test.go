package main

import (
	"strings"
	"testing"
)

func TestTraceMessagesFollowTheTracePathOnly(t *testing.T) {
	raw := `{"metadata":{"message":{"role":"ignored"}},` +
		`"traces":[{"nodes":[{"message":{"role":1,"role":" tool\n  call ","name":"bash","content":"ok"}},{"message":{"role":"  "}},{"message":"text"}]}],` +
		`"traces":[{"nodes":[{"message":{"role":"assistant","content":[{"type":"text","text":"part one"},"part two"],"tool_calls":[{"function":{"name":"grep","arguments":"{\"q\":1}"}}]}}]}]}`
	root, err := parseNode([]byte(raw))
	if err != nil {
		t.Fatal(err)
	}
	msgs := traceMessages(root)
	if len(msgs) != 2 {
		t.Fatalf("got %d messages: %+v", len(msgs), msgs)
	}
	if msgs[0].role != "tool call" || msgs[0].name != "bash" || msgs[0].text != "ok" {
		t.Fatalf("first message = %+v", msgs[0])
	}
	if want := "part one\npart two\n→ grep({\"q\":1})"; msgs[1].text != want {
		t.Fatalf("second message text = %q, want %q", msgs[1].text, want)
	}
	lines := fieldLines(root, msgs, 80)
	var roles []string
	for _, line := range lines {
		if line.messageRole != "" {
			roles = append(roles, line.messageRole)
		}
	}
	if strings.Join(roles, ",") != "tool call,assistant" {
		t.Fatalf("fields anchors %v do not match the trace messages", roles)
	}
}

func TestRoleSharesMergeRunsOfOneRole(t *testing.T) {
	shares := roleShares([]traceMessage{{role: "user", text: "abc"}, {role: "assistant", text: "abcdefg"}, {role: "assistant", text: "ab"}, {role: "user", text: "abcdefghij"}})
	var roles []string
	total := 0.0
	for _, s := range shares {
		roles = append(roles, s.role)
		total += s.share
	}
	if strings.Join(roles, ",") != "user,assistant,user" || total < 0.999 || total > 1.001 {
		t.Fatalf("shares = %+v", shares)
	}
}
