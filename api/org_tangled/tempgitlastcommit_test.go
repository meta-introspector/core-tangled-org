package org_tangled

import (
	"context"
	"testing"
)

type queryParams map[string]any

func (p *queryParams) LexDo(_ context.Context, _, _, _ string, params map[string]any, _, _ any) error {
	*p = params
	return nil
}

func TestLastCommitParameter(t *testing.T) {
	for _, flag := range [][]bool{nil, {false}, {true}} {
		var tree, entry queryParams
		_, err := TempGitGetTree(t.Context(), &tree, "", "HEAD", "did:plc:repo", flag...)
		if err != nil {
			t.Fatal(err)
		}
		_, err = TempGitGetEntry(t.Context(), &entry, "file", "HEAD", "did:plc:repo", flag...)
		if err != nil {
			t.Fatal(err)
		}
		for _, params := range []queryParams{tree, entry} {
			got, ok := params["includeLastCommit"]
			if ok != (len(flag) != 0) || (ok && got != flag[0]) {
				t.Fatalf("flag %v: got params %v", flag, params)
			}
		}
	}
}
