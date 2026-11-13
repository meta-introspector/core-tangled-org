package workflow

import (
	"bytes"
	"fmt"
	"regexp"

	"gopkg.in/yaml.v3"
)

// a file may hold several workflows under a top-level workflows key, each
// named by its key and run as if it were a file of that name
const workflowsKey = "workflows"

// names stay usable in urls, log paths and manual dispatch
var workflowNamePattern = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`)

// splits files that hold several workflows into one RawWorkflow each. a file
// without a workflows key passes through untouched. names must be unique
// across the pipeline, the first file to claim a name keeps it
func Expand(p RawPipeline) (RawPipeline, Diagnostics) {
	var out RawPipeline
	var diags Diagnostics
	seen := make(map[string]string, len(p))
	for _, file := range p {
		workflows, err := expandFile(file)
		if err != nil {
			diags.AddError(file.Name, err)
			continue
		}
		for _, w := range workflows {
			if other, taken := seen[w.Name]; taken {
				diags.AddError(file.Name, fmt.Errorf("workflow %q is already defined in %s", w.Name, other))
				continue
			}
			seen[w.Name] = file.Name
			out = append(out, w)
		}
	}
	return out, diags
}

func expandFile(file RawWorkflow) ([]RawWorkflow, error) {
	var doc yaml.Node
	if err := yaml.Unmarshal(file.Contents, &doc); err != nil || len(doc.Content) == 0 {
		// FromFile reports what's wrong with it, as it always has
		return []RawWorkflow{file}, nil
	}
	root := doc.Content[0]
	if root.Kind != yaml.MappingNode {
		return []RawWorkflow{file}, nil
	}
	var workflows *yaml.Node
	for i := 0; i+1 < len(root.Content); i += 2 {
		if root.Content[i].Value == workflowsKey {
			workflows = root.Content[i+1]
		}
	}
	if workflows == nil {
		return []RawWorkflow{file}, nil
	}
	if len(root.Content) != 2 {
		return nil, fmt.Errorf("a file with %s can't have other top-level keys, put them in each workflow", workflowsKey)
	}
	if workflows.Kind != yaml.MappingNode || len(workflows.Content) == 0 {
		return nil, fmt.Errorf("%s must map workflow names to workflows", workflowsKey)
	}

	out := make([]RawWorkflow, 0, len(workflows.Content)/2)
	for i := 0; i+1 < len(workflows.Content); i += 2 {
		name, body := workflows.Content[i].Value, workflows.Content[i+1]
		if !workflowNamePattern.MatchString(name) {
			return nil, fmt.Errorf("workflow name %q must start with a letter or digit and use only letters, digits, '.', '_' and '-'", name)
		}
		if body.Kind != yaml.MappingNode {
			return nil, fmt.Errorf("workflow %q must be a mapping", name)
		}
		var buf bytes.Buffer
		enc := yaml.NewEncoder(&buf)
		enc.SetIndent(2)
		if err := enc.Encode(body); err != nil {
			return nil, fmt.Errorf("workflow %q: %w", name, err)
		}
		if err := enc.Close(); err != nil {
			return nil, fmt.Errorf("workflow %q: %w", name, err)
		}
		out = append(out, RawWorkflow{Name: name, File: file.Name, Contents: buf.Bytes()})
	}
	return out, nil
}

// the file a workflow came from, which is its own name unless it shared a file
func (w RawWorkflow) SourceFile() string {
	if w.File != "" {
		return w.File
	}
	return w.Name
}
