package org_tangled

import lexutil "github.com/bluesky-social/indigo/lex/util"

func init() {
	lexutil.RegisterType(EventPushNSID, &EventPush{})
	lexutil.RegisterType(EventPullRequestNSID, &EventPullRequest{})
	lexutil.RegisterType(CiTriggerManualNSID, &CiTriggerManual{})
	lexutil.RegisterType(CiTriggerScheduleNSID, &CiTriggerSchedule{})
}
