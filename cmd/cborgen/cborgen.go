package main

import (
	cbg "github.com/whyrusleeping/cbor-gen"
	"tangled.org/core/api/org_tangled"
)

func main() {
	genCfg := cbg.Gen{
		MaxStringLength: 1_000_000,
	}

	if err := genCfg.WriteMapEncodersToFile(
		"api/org_tangled/cbor_gen.go",
		"org_tangled",
		org_tangled.ActorProfile{},
		org_tangled.CiSubscribePipelineLogs_Control{},
		org_tangled.CiSubscribePipelineLogs_Data{},
		org_tangled.CiTriggerManual{},
		org_tangled.CiTriggerManual_Pair{},
		org_tangled.CiTriggerSchedule{},
		org_tangled.EmbedCommit{},
		org_tangled.EventPullRequest{},
		org_tangled.EventPush{},
		org_tangled.FeedComment{},
		org_tangled.FeedReaction{},
		org_tangled.FeedStar{},
		org_tangled.FeedStar_Record{},
		org_tangled.FeedStar_Repo{},
		org_tangled.FeedSubscription{},
		org_tangled.FeedSubscription_Record{},
		org_tangled.FeedSubscription_Repo{},
		org_tangled.GitOid{},
		org_tangled.GitRefs{},
		org_tangled.GraphAttestation{},
		org_tangled.GraphCollaborator{},
		org_tangled.GraphFollow{},
		org_tangled.GraphVouch{},
		org_tangled.KeySshKey{},
		org_tangled.KeyUnspeccedGpgKey{},
		org_tangled.KnotBlock{},
		org_tangled.KnotMember{},
		org_tangled.LabelDefinition{},
		org_tangled.LabelDefs_LabelToken{},
		org_tangled.MarkupEmbedImage{},
		org_tangled.MarkupEmbedVideo{},
		org_tangled.MarkupMarkdown{},
		org_tangled.MarkupMarkdown_Inline{},
		org_tangled.MarkupMarkdown_MentionRecord{},
		org_tangled.MarkupMarkdown_MentionUser{},
		org_tangled.OrgMember{},
		org_tangled.OrgMemberAcceptance{},
		org_tangled.RepoArtifact{},
		org_tangled.RepoDeclaration{},
		org_tangled.RepoDefs_SourceExternal{},
		org_tangled.RepoDefs_SourceTangled{},
		org_tangled.RepoManifest{},
		org_tangled.RepoManifest_Declaration{},
		org_tangled.RepoReviewUnspeccedRound{},
		org_tangled.ReviewPatch{},
		org_tangled.ReviewPatch_Source{},
		org_tangled.SnippetString{},
		org_tangled.SnippetString_TextFile{},
		org_tangled.SpaceIndexerAllow{},
		org_tangled.SpaceIndexerBlocks{},
		org_tangled.TrackTicket{},
		org_tangled.TrackUnspeccedMilestone{},
	); err != nil {
		panic(err)
	}
}
