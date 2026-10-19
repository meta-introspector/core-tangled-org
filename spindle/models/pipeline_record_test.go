package models

import (
	"encoding/json"
	"testing"
)

func TestPushTriggerWithoutActorStillDecodes(t *testing.T) {
	old := `{"ref":"refs/heads/main","newCommit":"b","oldCommit":"a"}`
	var trigger PipelinePushTrigger
	if err := json.Unmarshal([]byte(old), &trigger); err != nil {
		t.Fatal(err)
	}
	if trigger.Actor != nil || trigger.Ref != "refs/heads/main" || trigger.NewCommit != "b" {
		t.Errorf("trigger = %+v", trigger)
	}
	out, err := json.Marshal(trigger)
	if err != nil || string(out) != old {
		t.Errorf("round trip = %s (err %v), want the old record back without an actor key", out, err)
	}
}
