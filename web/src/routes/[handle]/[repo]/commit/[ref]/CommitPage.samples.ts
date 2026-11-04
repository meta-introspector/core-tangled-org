import { toMirrorCommitDetail } from "#lib/api/knotmirror.ts";
import { commit, mirror } from "#lib/components/repo/CommitView.samples.ts";
import type { PageData } from "./$types";

export const sampleCommitPage: Awaited<PageData["commitPage"]> = {
	repoDid: "did:plc:repo",
	commit: toMirrorCommitDetail(commit),
	parent: "",
	changeId: "",
	diff: mirror.diff,
	diffSpec: undefined,
	diffError: undefined
};

export const sampleAuthor: Awaited<PageData["author"]> = {
	did: undefined,
	handle: undefined
};
