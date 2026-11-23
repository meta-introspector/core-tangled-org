package namespace

import (
	"fmt"
	"slices"
	"strconv"
	"strings"

	"tangled.org/core/spindle/engines/namespace/nsapi"
)

const listedItems = 5

type explained struct {
	text string
	err  error
}

func (e *explained) Error() string { return e.text }
func (e *explained) Unwrap() error { return e.err }

func explain(err error, paragraphs ...string) error {
	paragraphs = slices.DeleteFunc(slices.Clone(paragraphs), func(p string) bool { return strings.TrimSpace(p) == "" })
	return &explained{text: strings.Join(paragraphs, "\n\n"), err: err}
}

func bullets(items []string) string {
	lines := make([]string, 0, listedItems+1)
	for i, item := range items {
		if i == listedItems {
			lines = append(lines, fmt.Sprintf("- ... and %d more", len(items)-listedItems))
			break
		}
		lines = append(lines, "- "+item)
	}
	return strings.Join(lines, "\n")
}

func ticked(items []string) []string {
	out := make([]string, len(items))
	for i, item := range items {
		out[i] = "`" + item + "`"
	}
	return out
}

func osName(o nsapi.OS) string {
	if o == nsapi.MacOS {
		return "macOS"
	}
	return "Linux"
}

func nearest(s nsapi.Shape, vcpus, memoryGB []string) string {
	return fmt.Sprintf("%s/%s:%dx%d", s.OS, s.Arch, atLeast(int(s.VCPU), vcpus), atLeast(int(s.MemoryMiB/1024), memoryGB))
}

// the smallest offer at or above want, or the largest offer if none is
func atLeast(want int, offered []string) int {
	best := -1
	for _, o := range offered {
		n, err := strconv.Atoi(o)
		switch {
		case err != nil:
		case n >= want && (best < want || n < best):
			best = n
		case best < want && n > best:
			best = n
		}
	}
	if best < 0 {
		return want
	}
	return best
}
