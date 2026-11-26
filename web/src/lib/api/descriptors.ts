import {
	TYPE_COUNT,
	TYPE_MINIDOC,
	TYPE_REACTIONS,
	TYPE_REPO_VIEW,
	TYPE_VIEWER,
	countOf,
	type CountDescriptor,
	type DocDescriptor,
	type ReactionsDescriptor,
	type RepoViewDescriptor,
	type ViewerDescriptor,
	type Sidecar
} from "#lib/api/enrich.ts";

// author docs come back keyed by the author's did
export const REPO_OWNER_DOCS: DocDescriptor = {
	source: "org.tangled.repo.manifest:.repo",
	type: TYPE_MINIDOC
};
export const TICKET_AUTHOR_DOCS: DocDescriptor = {
	source: "org.tangled.track.ticket:.repo",
	type: TYPE_MINIDOC
};
export const COMMENT_AUTHOR_DOCS: DocDescriptor = {
	source: "org.tangled.feed.comment:.repo",
	type: TYPE_MINIDOC
};
export const REACTION_AUTHOR_DOCS: DocDescriptor = {
	source: "org.tangled.feed.reaction:.repo",
	type: TYPE_MINIDOC
};
export const REACTIONS: ReactionsDescriptor = {
	source: "org.tangled.feed.reaction:subject",
	type: TYPE_REACTIONS
};
export const REACTOR_DOCS: DocDescriptor = { source: REACTIONS.source, type: TYPE_MINIDOC };

// without a viewer the view has no star state, so cards can't tell starred from unknown
export const REPO_VIEW: RepoViewDescriptor = {
	source: "org.tangled.repo.manifest:.",
	type: TYPE_REPO_VIEW
};

export const REPO_COUNT: CountDescriptor = {
	source: "org.tangled.repo.manifest:subject",
	type: TYPE_COUNT
};
export const STRING_COUNT: CountDescriptor = {
	source: "org.tangled.snippet.string:subject",
	type: TYPE_COUNT
};
export const VOUCH_COUNT: CountDescriptor = {
	source: "org.tangled.graph.vouch:subject",
	type: TYPE_COUNT
};
export const STAR_VIEWER: ViewerDescriptor = {
	source: "org.tangled.feed.star:subject",
	type: TYPE_VIEWER
};
export const STAR_SUBJECT_DOCS: DocDescriptor = {
	source: "org.tangled.feed.star:subject",
	type: TYPE_MINIDOC
};
export const STARRED_COUNT: CountDescriptor = {
	source: "org.tangled.feed.star:.repo",
	type: TYPE_COUNT
};

// a follow's author is the follower and its subject is who they follow, so
// these look swapped
export const FOLLOWER_COUNT: CountDescriptor = {
	source: "org.tangled.graph.follow:subject",
	type: TYPE_COUNT
};
export const FOLLOWING_COUNT: CountDescriptor = {
	source: "org.tangled.graph.follow:.repo",
	type: TYPE_COUNT
};

export const PROFILE_ACTIVITY_COUNTS = [REPO_COUNT, STRING_COUNT, STARRED_COUNT, FOLLOWING_COUNT];

export const hasProfileActivity = (data: Sidecar, did: string): boolean =>
	PROFILE_ACTIVITY_COUNTS.some((descriptor) => countOf(data, did, descriptor) > 0);

export const FOLLOW_VIEWER: ViewerDescriptor = {
	source: "org.tangled.graph.follow:subject",
	type: TYPE_VIEWER
};
export const FOLLOWER_DOCS: DocDescriptor = {
	source: "org.tangled.graph.follow:.repo",
	type: TYPE_MINIDOC
};
export const FOLLOWING_DOCS: DocDescriptor = {
	source: "org.tangled.graph.follow:subject",
	type: TYPE_MINIDOC
};
export const COMMENT_COUNT: CountDescriptor = {
	source: "org.tangled.feed.comment:subject",
	type: TYPE_COUNT
};
export const MEMBER_DOCS: DocDescriptor = {
	source: "org.tangled.org.member:.repo",
	type: TYPE_MINIDOC
};
