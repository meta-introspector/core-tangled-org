package spindle

import (
	"testing"

	"github.com/stretchr/testify/assert"

	"tangled.org/core/workflow"
)

func TestFilterWorkflows(t *testing.T) {
	wf := func(name string) *workflow.WorkflowSpec {
		return &workflow.WorkflowSpec{Name: name}
	}

	tests := []struct {
		name      string
		workflows []*workflow.WorkflowSpec
		only      []string
		want      []string
	}{
		{
			name:      "narrows to named workflows",
			workflows: []*workflow.WorkflowSpec{wf("ci"), wf("lint"), wf("deploy")},
			only:      []string{"ci", "deploy"},
			want:      []string{"ci", "deploy"},
		},
		{
			name:      "names not present are dropped",
			workflows: []*workflow.WorkflowSpec{wf("ci")},
			only:      []string{"ci", "ghost"},
			want:      []string{"ci"},
		},
		{
			name:      "no overlap yields nothing",
			workflows: []*workflow.WorkflowSpec{wf("ci")},
			only:      []string{"lint"},
			want:      nil,
		},
		{
			name:      "nil entries are skipped",
			workflows: []*workflow.WorkflowSpec{nil, wf("ci")},
			only:      []string{"ci"},
			want:      []string{"ci"},
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := filterWorkflows(tt.workflows, tt.only)
			var names []string
			for _, w := range got {
				names = append(names, w.Name)
			}
			assert.Equal(t, tt.want, names)
		})
	}
}
