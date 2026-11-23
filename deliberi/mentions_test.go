package deliberi

import (
	"reflect"
	"testing"
)

func userMention(did string) markdownMention {
	return markdownMention{Type: mentionUserType, Did: did}
}

func TestMentionDidsReadsBoundUsers(t *testing.T) {
	body := &markdownText{
		Text: "hey @bob.tngl.sh and @carol.tngl.sh, see #12",
		Mentions: []markdownMention{
			userMention("did:plc:bob"),
			{Type: "org.tangled.markup.markdown#mentionRecord"},
			userMention("did:plc:carol"),
		},
	}
	got := mentionDids(editorDid, body)
	want := []string{"did:plc:bob", "did:plc:carol"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestMentionDidsDropsAuthorRepeatsAndBadDids(t *testing.T) {
	body := &markdownText{Mentions: []markdownMention{
		userMention(editorDid),
		userMention("did:plc:bob"),
		userMention("did:plc:bob"),
		userMention("bob.tngl.sh"),
	}}
	got := mentionDids(editorDid, body)
	want := []string{"did:plc:bob"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
}

func TestMentionDidsIgnoresUnboundHandles(t *testing.T) {
	if got := mentionDids(editorDid, &markdownText{Text: "cc @bob.tngl.sh"}); got != nil {
		t.Fatalf("got %v, want nil: a handle with no binding is not a mention", got)
	}
}

func TestMentionDidsNoBody(t *testing.T) {
	if got := mentionDids(editorDid, nil); got != nil {
		t.Fatalf("got %v, want nil", got)
	}
}
