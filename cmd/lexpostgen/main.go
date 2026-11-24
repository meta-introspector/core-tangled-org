package main

import (
	"bytes"
	"fmt"
	"go/format"
	"os"
)

const pipelinePath = "api/org_tangled/cidefs.go"

func replaceOnce(source, old, new []byte) []byte {
	if bytes.Count(source, old) != 1 {
		panic(fmt.Sprintf("expected one generated match, got %d", bytes.Count(source, old)))
	}
	return bytes.Replace(source, old, new, 1)
}

// lexgen omits false even when the default is true
func optionalLastCommit(path string) {
	source, err := os.ReadFile(path)
	if err != nil {
		panic(err)
	}
	source = replaceOnce(source,
		[]byte("includeLastCommit bool, path string, ref string, repo string)"),
		[]byte("path string, ref string, repo string, includeLastCommit ...bool)"))
	source = replaceOnce(source,
		[]byte("if includeLastCommit {\n\t\tparams[\"includeLastCommit\"] = includeLastCommit"),
		[]byte("if len(includeLastCommit) > 0 {\n\t\tparams[\"includeLastCommit\"] = includeLastCommit[0]"))
	if err := os.WriteFile(path, source, 0o644); err != nil {
		panic(err)
	}
}

func main() {
	optionalLastCommit("api/org_tangled/tempgitgetTree.go")
	optionalLastCommit("api/org_tangled/tempgitgetEntry.go")
	source, err := os.ReadFile(pipelinePath)
	if err != nil {
		panic(err)
	}
	start := []byte("type CiDefs_Pipeline_Trigger struct {\n")
	if bytes.Count(source, start) != 1 {
		panic("expected one CiDefs_Pipeline_Trigger struct")
	}
	// patch only the trigger union and its methods; other unions in the file stay as generated
	at := bytes.Index(source, start)
	stop := len(source)
	if next := bytes.Index(source[at+len(start):], []byte("\ntype ")); next >= 0 {
		stop = at + len(start) + next
	}
	head, tail := source[:at], source[stop:]
	source = source[at:stop:stop]
	end := bytes.Index(source, []byte("\n}")) + 1
	source = append(source[:end:end], append([]byte("\tUnknown json.RawMessage\n"), source[end:]...)...)
	source = replaceOnce(source,
		[]byte("\treturn nil, fmt.Errorf(\"cannot marshal empty enum\")"),
		[]byte("\tif t.Unknown != nil {\n\t\treturn t.Unknown, nil\n\t}\n\treturn nil, fmt.Errorf(\"cannot marshal empty enum\")"),
	)
	source = replaceOnce(source,
		[]byte("\ttyp, err := util.TypeExtract(b)\n\tif err != nil {\n\t\treturn err\n\t}\n\n\tswitch typ {"),
		[]byte("\ttyp, err := util.TypeExtract(b)\n\tif err != nil {\n\t\treturn err\n\t}\n\n\t*t = CiDefs_Pipeline_Trigger{}\n\tswitch typ {"),
	)
	source = replaceOnce(source,
		[]byte("\tdefault:\n\t\treturn nil\n\t}\n}"),
		[]byte("\tdefault:\n\t\tt.Unknown = append(t.Unknown[:0], b...)\n\t\treturn nil\n\t}\n}"),
	)
	source = append(append(append([]byte{}, head...), source...), tail...)
	if source, err = format.Source(source); err != nil {
		panic(err)
	}
	if err := os.WriteFile(pipelinePath, source, 0o644); err != nil {
		panic(err)
	}
}
