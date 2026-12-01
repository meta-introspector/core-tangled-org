// Package pbt holds the helpers our rapid tests share.
package pbt

import (
	"cmp"
	"flag"
	"fmt"
	"maps"
	"os"
	"slices"
	"strconv"
	"testing"

	"pgregory.net/rapid"
)

// Actions goes to rapid.T.Repeat, with "" as the invariant.
type Actions = map[string]func(*rapid.T)

// Weighted repeats actions under numbered names (insert~2) because rapid has
// no weights. 0 drops an action, and a missing weight counts as 1.
func Weighted(actions Actions, weights map[string]int) Actions {
	out := make(Actions, len(actions))
	for _, name := range slices.Sorted(maps.Keys(actions)) {
		action := actions[name]
		if name == "" {
			out[name] = action
			continue
		}
		w, ok := weights[name]
		if !ok {
			w = 1
		}
		for i := range w {
			if i == 0 {
				out[name] = action
			} else {
				out[fmt.Sprintf("%s~%d", name, i+1)] = action
			}
		}
	}
	return out
}

// Swarm keeps each action with probability keep, picked once per case, so a case
// only runs part of the machine. at least one stays on because Repeat fails if none are left.
func Swarm(t *rapid.T, actions Actions, keep float64) Actions {
	out := make(Actions, len(actions))
	kept := 0
	for _, name := range Sorted(actions) {
		action := actions[name]
		if name == "" {
			out[name] = action
			continue
		}
		// rapid's float draws are skewed, so this uses ints
		if rapid.IntRange(0, 99).Draw(t, "keep "+name) < int(keep*100) {
			out[name] = action
			kept++
		}
	}
	if kept == 0 {
		first := Sorted(actions)[0]
		if first == "" {
			first = Sorted(actions)[1]
		}
		out[first] = actions[first]
	}
	return out
}

// OnlyIf skips the rest of an action unless cond holds. call it before
// touching state, because rapid drops skipped steps from the trace and replay diverges.
func OnlyIf(t *rapid.T, cond bool, why string) {
	t.Helper()
	if !cond {
		t.Skip(why)
	}
}

func Scale(quick, full int) int {
	if os.Getenv("PBT_FULL") == "1" {
		return full
	}
	return quick
}

// Check runs checks cases by default, or rapid's own count with PBT_FULL=1,
// RAPID_CHECKS or -rapid.checks. it sets rapid's global flag, so skip t.Parallel.
func Check(t *testing.T, checks int, prop func(*rapid.T)) {
	t.Helper()
	set := os.Getenv("PBT_FULL") == "1" || os.Getenv("RAPID_CHECKS") != ""
	flag.Visit(func(f *flag.Flag) { set = set || f.Name == "rapid.checks" })
	if !set {
		before := flag.Lookup("rapid.checks").Value.String()
		flag.Set("rapid.checks", strconv.Itoa(checks))
		defer flag.Set("rapid.checks", before)
	}
	rapid.Check(t, prop)
}

// Sorted returns a map's keys in order. use it to range maps in rapid tests,
// because random map order makes shrunk traces fail to reproduce.
func Sorted[K cmp.Ordered, V any](m map[K]V) []K {
	return slices.Sorted(maps.Keys(m))
}

func SortedRange[K cmp.Ordered, V any](m map[K]V, f func(K, V)) {
	for _, k := range Sorted(m) {
		f(k, m[k])
	}
}
