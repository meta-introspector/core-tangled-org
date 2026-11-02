import type {
	NotificationActor,
	NotificationSummary,
	NotificationType
} from "#lib/components/notifications/types.ts";

const actor: NotificationActor = { did: "did:plc:sample", handle: "alice.tngl.sh" };
const repo = { ownerHandle: "tangled.org", name: "core" };

const sample = (id: number, type: NotificationType, title?: string): NotificationSummary => ({
	uri: `at://did:plc:sample/notification/${id}`,
	id,
	type,
	read: false,
	createdAt: "2026-08-19T12:00:00Z",
	actor,
	repo,
	...(title && {
		subject: {
			kind: type.startsWith("issue") ? ("issue" as const) : ("pull" as const),
			uri: `at://did:plc:sample/sh.tangled.repo.pull/${id}`,
			number: String(200 + id),
			title
		}
	})
});

export const workSkeleton: NotificationSummary[] = [
	sample(1, "pull_created", "spindle: retry a workflow after a knot timeout"),
	sample(2, "issue_commented", "web: keep the diff tree open between visits"),
	sample(3, "issue_assigned", "knot: stream large blobs instead of buffering them"),
	sample(4, "pull_merged", "web: port the notifications page to svelte")
];

export const socialSkeleton: NotificationSummary[] = [
	sample(5, "followed"),
	sample(6, "repo_starred"),
	sample(7, "followed"),
	sample(8, "repo_starred"),
	sample(9, "followed"),
	sample(10, "repo_starred")
];

export const previewSkeleton: NotificationSummary[] = [
	...workSkeleton.slice(0, 3),
	...socialSkeleton.slice(0, 2)
];
