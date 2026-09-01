// mirrors org.tangled.temp.notification.listNotifications#notification, plus the
// repo and issue/pull details the appview page renders. the xrpc method only
// hands back at-uris for those, so a real loader has to hydrate them from bobbin
// before it can build this shape.
export type NotificationType =
	| "repo_starred"
	| "followed"
	| "issue_created"
	| "issue_commented"
	| "issue_closed"
	| "issue_reopen"
	| "issue_assigned"
	| "issue_unassigned"
	| "pull_created"
	| "pull_commented"
	| "pull_merged"
	| "pull_closed"
	| "pull_reopen"
	| "pull_assigned"
	| "pull_unassigned"
	| "user_mentioned"
	| "knot_invited"
	| "collaborator_invited";

export type NotificationCategory = "work" | "social";

export type CategoryFilter = NotificationCategory | "all";

export type ReadFilter = "inbox" | "unread";

export interface NotificationActor {
	did: string;
	handle: string;
}

export interface NotificationRepo {
	ownerHandle: string;
	name: string;
}

export interface NotificationKnot {
	did: string;
	domain: string;
}

export interface NotificationSubject {
	kind: "issue" | "pull";
	uri: string;
	number: string;
	title: string;
}

export interface NotificationSummary {
	uri: string;
	id?: number;
	type: NotificationType;
	read: boolean;
	createdAt: string;
	actor: NotificationActor;
	repo?: NotificationRepo;
	knot?: NotificationKnot;
	subject?: NotificationSubject;
}

export interface NotificationGroups {
	today: NotificationSummary[];
	thisWeek: NotificationSummary[];
	older: NotificationSummary[];
}
