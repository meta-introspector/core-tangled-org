// fixture notifications for the page and the stories. the xrpc method behind
// this page hands back at-uris rather than repo names and titles, so nothing
// reads from it yet.

import type { NotificationSummary } from "./types";

const minutes = (n: number) => n * 60_000;

// anchored on import so the date buckets stay populated whenever this runs
const base = Date.now();
const ago = (mins: number) => new Date(base - minutes(mins)).toISOString();

const alice = { did: "did:plc:oky5czdrnfjpqslsw2a5iclo", handle: "alice.tngl.sh" };
const bob = { did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "bob.tngl.sh" };
const carol = { did: "did:plc:7hbfxfxqxcbszrfhbvlnvxzq", handle: "carol.tngl.sh" };
const dave = { did: "did:plc:kx4mzvhqrjpwqmvlbdxdlbnn", handle: "dave.tngl.sh" };

const core = { ownerHandle: "tangled.org", name: "core" };
const knot = { ownerHandle: "tangled.org", name: "knot" };

export const notifications: NotificationSummary[] = [
	{
		id: 1,
		type: "user_mentioned",
		read: false,
		createdAt: ago(4),
		actor: alice,
		repo: core,
		subject: {
			kind: "pull",
			number: 214,
			title: "spindle: retry a workflow after a knot timeout"
		}
	},
	{
		id: 2,
		type: "pull_created",
		read: false,
		createdAt: ago(26),
		actor: bob,
		repo: core,
		subject: { kind: "pull", number: 213, title: "web: port the notifications page to svelte" }
	},
	{
		id: 3,
		type: "repo_starred",
		read: false,
		createdAt: ago(51),
		actor: carol,
		repo: core
	},
	{
		id: 4,
		type: "issue_commented",
		read: true,
		createdAt: ago(190),
		actor: dave,
		repo: knot,
		subject: {
			kind: "issue",
			number: 87,
			title: "packfile upload stalls on large repositories"
		}
	},
	{
		id: 5,
		type: "followed",
		read: false,
		createdAt: ago(320),
		actor: dave
	},
	{
		id: 6,
		type: "issue_assigned",
		read: true,
		createdAt: ago(60 * 26),
		actor: alice,
		repo: core,
		subject: {
			kind: "issue",
			number: 402,
			title: "settings: the email tab drops its drill-down"
		}
	},
	{
		id: 7,
		type: "pull_merged",
		read: true,
		createdAt: ago(60 * 30),
		actor: bob,
		repo: core,
		subject: {
			kind: "pull",
			number: 208,
			title: "appview: resolve handles inside the timeline feed"
		}
	},
	{
		id: 8,
		type: "followed",
		read: true,
		createdAt: ago(60 * 40),
		actor: carol
	},
	{
		id: 9,
		type: "issue_created",
		read: false,
		createdAt: ago(60 * 55),
		actor: carol,
		repo: knot,
		subject: {
			kind: "issue",
			number: 91,
			title: "git hooks reject a push with no error message"
		}
	},
	{
		id: 10,
		type: "pull_closed",
		read: true,
		createdAt: ago(60 * 24 * 5),
		actor: dave,
		repo: core,
		subject: { kind: "pull", number: 199, title: "drop the legacy avatar worker" }
	},
	{
		id: 11,
		type: "repo_starred",
		read: true,
		createdAt: ago(60 * 24 * 6),
		actor: alice,
		repo: knot
	},
	{
		id: 12,
		type: "issue_closed",
		read: true,
		createdAt: ago(60 * 24 * 9),
		actor: bob,
		repo: core,
		subject: { kind: "issue", number: 377, title: "dark mode inverts the button group seam" }
	},
	{
		id: 13,
		type: "pull_commented",
		read: true,
		createdAt: ago(60 * 24 * 12),
		actor: alice,
		repo: knot,
		subject: {
			kind: "pull",
			number: 64,
			title: "knot: verify the owner signature before a fetch"
		}
	},
	{
		id: 14,
		type: "issue_reopen",
		read: true,
		createdAt: ago(60 * 24 * 15),
		actor: carol,
		repo: core,
		subject: {
			kind: "issue",
			number: 311,
			title: "pipelines tab shows a stale workflow status"
		}
	},
	{
		id: 15,
		type: "pull_unassigned",
		read: true,
		createdAt: ago(60 * 24 * 21),
		actor: bob,
		repo: core,
		subject: { kind: "pull", number: 180, title: "camo: cache remote images for a week" }
	}
];
