package pbt

import (
	"slices"
	"testing"

	"pgregory.net/rapid"
)

func TestWeightedKeepsEveryActionAndTheInvariant(t *testing.T) {
	actions := Actions{"a": func(*rapid.T) {}, "b": func(*rapid.T) {}, "": func(*rapid.T) {}}
	got := Weighted(actions, map[string]int{"a": 3, "b": 0})

	for _, name := range []string{"a", "a~2", "a~3", ""} {
		if _, ok := got[name]; !ok {
			t.Errorf("missing %q in %v", name, Sorted(got))
		}
	}
	for _, name := range []string{"b", "b~2"} {
		if _, ok := got[name]; ok {
			t.Errorf("weight 0 kept %q", name)
		}
	}
}

func TestWeightedShiftsTheOdds(t *testing.T) {
	var heavy, light int
	rapid.Check(t, func(t *rapid.T) {
		actions := Weighted(Actions{
			"heavy": func(*rapid.T) { heavy++ },
			"light": func(*rapid.T) { light++ },
		}, map[string]int{"heavy": 9, "light": 1})
		names := rapid.SampledFrom(Sorted(actions))
		for range 10 {
			actions[names.Draw(t, "action")](t)
		}
	})
	if heavy <= light {
		t.Errorf("heavy %d, light %d: the weights did not shift the odds", heavy, light)
	}
}

func TestSwarmPicksTheSubsetOncePerCase(t *testing.T) {
	kept := map[string]int{}
	dropped := map[string]int{}
	rapid.Check(t, func(t *rapid.T) {
		enabled := Swarm(t, Actions{
			"a": func(*rapid.T) {},
			"b": func(*rapid.T) {},
			"c": func(*rapid.T) {},
		}, 0.5)
		if len(enabled) == 0 {
			t.Fatal("swarm dropped every action")
		}
		for _, name := range []string{"a", "b", "c"} {
			_, ok := enabled[name]
			if ok {
				kept[name]++
			} else {
				dropped[name]++
			}
		}
	})
	for _, name := range []string{"a", "b", "c"} {
		if kept[name] == 0 || dropped[name] == 0 {
			t.Errorf("%q kept %d, dropped %d: want both over many cases", name, kept[name], dropped[name])
		}
	}
}

func TestSwarmKeepsTheInvariantAndOneAction(t *testing.T) {
	var checks int
	rapid.Check(t, func(t *rapid.T) {
		enabled := Swarm(t, Actions{
			"a": func(*rapid.T) {},
			"":  func(*rapid.T) { checks++ },
		}, 0)
		t.Repeat(enabled)
	})
	if checks == 0 {
		t.Error("the invariant never ran")
	}
}

func TestOnlyIfSkipsInsideRepeat(t *testing.T) {
	var mutated, skipped int
	rapid.Check(t, func(t *rapid.T) {
		t.Repeat(Actions{
			"maybe": func(t *rapid.T) {
				ok := rapid.Bool().Draw(t, "ok")
				OnlyIf(t, ok, "nothing to do")
				mutated++
			},
			"count": func(t *rapid.T) { skipped++ },
		})
	})
	if mutated == 0 || skipped == 0 {
		t.Errorf("mutated %d, count %d: want both to run", mutated, skipped)
	}
	if mutated >= skipped {
		t.Errorf("mutated %d of %d draws: OnlyIf never skipped", mutated, skipped)
	}
}

func TestSortedRangeVisitsEveryEntryInOrder(t *testing.T) {
	var keys []int
	SortedRange(map[int]string{3: "c", 1: "a", 2: "b"}, func(k int, v string) { keys = append(keys, k) })
	if want := []int{1, 2, 3}; !slices.Equal(keys, want) {
		t.Errorf("keys = %v, want %v", keys, want)
	}
}

func TestCheckRunsTheQuickCountUnlessFull(t *testing.T) {
	runs := 0
	Check(t, 7, func(*rapid.T) { runs++ })
	if runs != 7 {
		t.Errorf("quick check ran %d cases, want 7", runs)
	}

	t.Setenv("PBT_FULL", "1")
	runs = 0
	Check(t, 7, func(*rapid.T) { runs++ })
	if runs <= 7 {
		t.Errorf("full check ran %d cases, want rapid's own count", runs)
	}
}
