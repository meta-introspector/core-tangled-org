import { mockActivity } from "#lib/components/landing/hero/mock.ts";
import type { Notification } from "#lib/components/landing/hero/notifications.ts";
import type { Update } from "#lib/components/landing/updates/updates.ts";

/*
 * Sample live data for the landing's stories: the hero's activity stack and the Recent
 * updates cards, one of each kind. Stands in for what the home page fetches.
 */

const DOLLY = "/logos/dolly.svg";

/** The hero stack's sample: the recorded timeline snapshot the hero falls back to. */
export const activity: Notification[] = mockActivity;

const DAY = 24 * 60 * 60 * 1000;
const daysAgo = (n: number) => new Date(Date.now() - n * DAY).toISOString();

export const social: Update = {
	kind: "social",
	id: "social",
	href: "https://bsky.app/profile/tangled.org",
	at: daysAgo(3),
	name: "Tangled",
	handle: "tangled.org",
	avatar: DOLLY,
	text: "Stacked pull requests are out of beta: push a jj stack, review it round by round.",
	counts: [128, 24, 9]
};

export const blog: Update = {
	kind: "blog",
	id: "blog",
	href: "https://blog.tangled.org/stacking/",
	at: daysAgo(12),
	title: "Stacking pull requests with Jujutsu",
	summary: "Small, reviewable chunks, interdiffs between rounds, and how it works under the hood."
};

export const changelog: Update = {
	kind: "changelog",
	id: "changelog",
	href: "https://blog.tangled.org",
	at: daysAgo(20),
	text: "Spindle workflows now run in microVMs, with cached Nix stores between runs."
};

export const announcement: Update = {
	kind: "announcement",
	id: "announcement",
	href: "https://blog.tangled.org",
	at: daysAgo(30),
	title: "Vouching is here",
	body: [
		"Vouch for the people you trust, and see who your circle trusts in turn.",
		"Run `tangled vouch` or use the shield on any profile."
	]
};

export const updates: Update[] = [
	social,
	blog,
	changelog,
	announcement,
	{ ...social, id: "social-2", at: daysAgo(40) }
];
