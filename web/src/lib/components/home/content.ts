import GitMerge from "$icon/git-merge";
import GitPullRequest from "$icon/git-pull-request";
import GitPullRequestClosed from "$icon/git-pull-request-closed";
import HardDrive from "$icon/hard-drive";
import ShieldCheck from "$icon/shield-check";
import Snowflake from "$icon/snowflake";
import type { Handle } from "@atcute/lexicons";
import type { PullSubmission } from "#lib/api/index.ts";
import type * as OrgTangledActorDefs from "#lib/api/lexicons/types/org/tangled/actor/defs.ts";
import type * as OrgTangledFeedGetTimeline from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";
import type * as OrgTangledRepoDefs from "#lib/api/lexicons/types/org/tangled/repo/defs.ts";
import type { ChatCue, ChatScript } from "#lib/components/home/chat.ts";
import type { FeatureCardVariants } from "#lib/components/home/FeatureCard.svelte";
import ShieldDirectDenounce from "#lib/components/icons/ShieldDirectDenounce.svelte";
import ShieldDirectVouch from "#lib/components/icons/ShieldDirectVouch.svelte";
import type { CommitSummary } from "#lib/components/repo/types.ts";
import type { Component } from "svelte";
import type { SvelteHTMLElements } from "svelte/elements";

interface StackChange {
	changeId: string;
	subjects: string[];
	stats: [number, number][];
}

const stackChanges: StackChange[] = [
	{
		changeId: "kwqzrmls",
		subjects: [
			"knotmirror: add mirror table",
			"knotmirror: add a mirror table",
			"knotmirror: add a mirror table and migrations",
			"knotmirror: add a mirror table and its migrations"
		],
		stats: [
			[180, 2],
			[196, 4],
			[205, 4],
			[212, 4]
		]
	},
	{
		changeId: "ptnovxyu",
		subjects: [
			"knotmirror: fetch upstream refs",
			"knotmirror: fetch refs from upstream",
			"knotmirror: fetch refs from upstream knot",
			"knotmirror: fetch refs from the upstream knot"
		],
		stats: [
			[74, 9],
			[88, 14],
			[91, 18],
			[96, 18]
		]
	},
	{
		changeId: "yzmlqtsr",
		subjects: [
			"appview: show mirrored repos",
			"appview: show mirrored repos on profiles",
			"appview: surface mirrored repos on profiles",
			"appview: surface mirrored repos on the profile page"
		],
		stats: [
			[29, 3],
			[35, 6],
			[38, 7],
			[41, 7]
		]
	},
	{
		changeId: "nrwxkupo",
		subjects: [
			"web: mirror badge",
			"web: add a mirror badge",
			"web: mirror badge and sync button",
			"web: mirror badge and a sync-now button"
		],
		stats: [
			[31, 2],
			[44, 5],
			[58, 10],
			[63, 12]
		]
	}
];

const fakeSha = (seed: string) => {
	let out = "";
	let h = 2166136261;
	for (let round = 0; out.length < 40; round++) {
		for (const c of `${seed}:${round}`) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
		out += (h >>> 0).toString(16).padStart(8, "0");
	}
	return out.slice(0, 40);
};

export const stackRevisions: CommitSummary[][] = stackChanges[0]!.subjects.map((_, v) =>
	stackChanges.map(({ changeId, subjects, stats }, i) => {
		const hash = fakeSha(`${changeId}-v${v}`);
		const [insertions, deletions] = stats[v]!;
		return {
			hash,
			shortHash: hash.slice(0, 8),
			subject: subjects[v]!,
			authorName: "wren",
			authorEmail: "wren@example.com",
			authorHandle: "wren.tngl.sh",
			body: "",
			changeId,
			stat: { insertions, deletions },
			when: new Date(Date.UTC(2026, 8, 28, 1 + v * 3, i * 7)).toISOString()
		};
	})
);

export const stackVersions: PullSubmission[] = stackRevisions.map((commits, v) => ({
	head: commits.at(-1)!.hash,
	base: "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c",
	createdAt: new Date(Date.UTC(2026, 8, 28, 2 + v * 3)).toISOString()
}));

export interface Feature {
	tone: FeatureCardVariants["tone"];
	icon: Component<SvelteHTMLElements["svg"]>;
	title: string;
	href: string;
	body: string[];
	demo: "stack" | "globe" | "spindle" | "vouch";
}

export const features: Feature[] = [
	{
		tone: "paper",
		icon: GitPullRequest,
		title: "Reimagined\npull requests",
		href: "https://blog.tangled.org/stacking",
		body: [
			"Break down large features into small, reviewable chunks. Stack changes on top of each other and ship faster with interdiff code-reviews.",
			"Tangled natively supports stacking using Jujutsu."
		],
		demo: "stack"
	},
	{
		tone: "stone",
		icon: HardDrive,
		title: "Run it at home",
		href: "https://docs.tangled.org/knots/self-hosting/",
		body: [
			"Host your repositories on your own infrastructure with knots. Run CI on your own machines with spindles.",
			"Don't want to self-host? All are welcome on our hosted instances."
		],
		demo: "globe"
	},
	{
		tone: "paper",
		icon: Snowflake,
		title: "Powerful CI",
		href: "https://blog.tangled.org/spindle-microvm/",
		body: [
			"Run your CI in NixOS powered microVMs. Build containers with Docker or set up services like Postgres and Redis.",
			"Inputs are cached, making subsequent runs quick."
		],
		demo: "spindle"
	},
	{
		tone: "stone",
		icon: ShieldCheck,
		title: "Build a web of trust",
		href: "https://blog.tangled.org/vouching",
		body: [
			"Vouching serves as a signal of trust to your circle. If you trust a contributor, vouch for them. A shield icon is shown against their profile to let your circle know that you trust them."
		],
		demo: "vouch"
	}
];

export interface KnotPin {
	lat: number;
	lon: number;
	host: string;
}

export const knotPins: KnotPin[] = [
	{ lat: 59.9, lon: 10.7, host: "knot.fjord.no" },
	{ lat: 19.4, lon: -99.1, host: "knot.axolotl.mx" },
	{ lat: -12.0, lon: -77.0, host: "knot.alpaca.pe" },
	{ lat: -18.9, lon: 47.5, host: "knot.baobab.mg" },
	{ lat: 6.5, lon: 3.4, host: "knot.jollof.ng" },
	{ lat: 33.6, lon: -7.6, host: "knot.souk.ma" },
	{ lat: 35.7, lon: 139.7, host: "knot.kitsune.jp" },
	{ lat: 12.9, lon: 77.6, host: "knot.chai.in" },
	{ lat: -6.2, lon: 106.8, host: "knot.komodo.id" },
	{ lat: -41.3, lon: 174.8, host: "knot.kea.nz" }
];

export interface SocialPostData {
	handle: string;
	name: string;
	text: string;
	likes: number;
	reposts: number;
	replies: number;
	age: string;
}

export const socialPosts: SocialPostData[] = [
	{
		handle: "juniper.dev",
		name: "Juniper",
		text: "stacked PRs on tangled have ruined every other forge for me. jj + round-based review is just how code review should feel.",
		likes: 214,
		reposts: 31,
		replies: 18,
		age: "2h"
	},
	{
		handle: "kestrel.sh",
		name: "Kestrel",
		text: "moved my dotfiles onto a knot running on a raspberry pi in my closet. zero drama. still federated. very cute.",
		likes: 96,
		reposts: 12,
		replies: 9,
		age: "5h"
	},
	{
		handle: "pixel.pet",
		name: "pixel",
		text: "the nix microVM CI is absurdly fast once the cache is warm. 40s from push to green on a monorepo 🟢",
		likes: 158,
		reposts: 22,
		replies: 14,
		age: "7h"
	},
	{
		handle: "sage.sh",
		name: "sage",
		text: "opened my first PR on tangled with my bluesky account. no new login, no new password, just vibes.",
		likes: 73,
		reposts: 5,
		replies: 3,
		age: "9h"
	},
	{
		handle: "fennel.moe",
		name: "Fennel",
		text: "love that my repo lives on my own server and people can still star it, fork it and send patches from anywhere on the network.",
		likes: 132,
		reposts: 17,
		replies: 11,
		age: "12h"
	},
	{
		handle: "clover.tngl.sh",
		name: "clover",
		text: "the timeline is genuinely fun?? watching friends star repos and push stuff feels like early github in the best way",
		likes: 187,
		reposts: 26,
		replies: 20,
		age: "1d"
	},
	{
		handle: "wren.tngl.sh",
		name: "wren",
		text: "picked up a good-first-issue on tangled/core last night and it got merged this morning. contributor onboarding: ✨",
		likes: 64,
		reposts: 8,
		replies: 6,
		age: "1d"
	},
	{
		handle: "birch.tngl.sh",
		name: "birch",
		text: "self-hosting a knot took me one nixos module and ten minutes. the docs are that good.",
		likes: 119,
		reposts: 15,
		replies: 7,
		age: "2d"
	}
];

const opened = (actor: string): ChatCue => ({
	at: 300,
	line: {
		kind: "event",
		icon: GitPullRequest,
		actor,
		action: "opened",
		target: "a pull request"
	}
});

export const vouchChats = {
	vouch: {
		contact: "alice.tngl.sh",
		label: "A chat: alice.tngl.sh opens a pull request and explains how they tracked down the bug, and you merge it and vouch for them.",
		cues: [
			opened("alice.tngl.sh"),
			{
				at: 1100,
				line: { kind: "message", side: "sent", text: "nice, how did you track it down?" }
			},
			{
				at: 1800,
				line: {
					kind: "message",
					side: "received",
					text: "bisected it to the cache key change"
				}
			},
			{
				at: 2600,
				line: {
					kind: "event",
					icon: GitMerge,
					actor: "You",
					action: "merged",
					target: "this pull request"
				}
			},
			{
				at: 3400,
				line: {
					kind: "event",
					icon: ShieldDirectVouch,
					actor: "You",
					action: "vouched for",
					target: "alice.tngl.sh",
					badge: true
				}
			}
		]
	},
	denounce: {
		contact: "alice.tngl.sh",
		label: "A chat: alice.tngl.sh opens a pull request, you ask how it fixes the bug, they say they just asked AI, and you close the pull request and denounce them.",
		cues: [
			opened("alice.tngl.sh"),
			{
				at: 1100,
				line: { kind: "message", side: "sent", text: "how does this PR fix the bug?" }
			},
			{ at: 1800, line: { kind: "message", side: "received", text: "idk, i just asked AI" } },
			{
				at: 2600,
				line: {
					kind: "event",
					icon: GitPullRequestClosed,
					actor: "You",
					action: "closed",
					target: "this pull request"
				}
			},
			{
				at: 3400,
				line: {
					kind: "event",
					icon: ShieldDirectDenounce,
					actor: "You",
					action: "denounced",
					target: "alice.tngl.sh",
					tone: "danger",
					badge: true
				}
			}
		]
	}
} satisfies Record<string, ChatScript>;

type TimelineItem = OrgTangledFeedGetTimeline.TimelineItem;

const CID = "bafyreib2rxk3rybk3aobmv5cjuql3bm2twh4jo5uxgf2tsxh6o4kbmpjaa";
const EVENT_AT = "2026-10-01T12:00:00Z";

const user = (
	handle: Handle,
	id: string
): Pick<OrgTangledActorDefs.ProfileViewBasic, "did" | "handle"> => ({
	did: `did:plc:${id}`,
	handle
});

const users = {
	alice: user("alice.tngl.sh", "qfpnj4og54vl56wngdriaxug"),
	juniper: user("juniper.dev", "k3vxmd2xnqhy6ftlgruyw4ze"),
	sage: user("sage.sh", "b7ijzdg4kxaf2pnwcxq5h3lo"),
	fennel: user("fennel.moe", "4mwzrnqc6jsg7tdlxk2yoe5v"),
	pixel: user("pixel.pet", "z2hxtla6qrybm3ce7vpkon4j"),
	clover: user("clover.tngl.sh", "wd5gqhnb3xkp7rlyzo2aejc6"),
	wren: user("wren.tngl.sh", "r6oyjvk2tdm4qczxbnf7ugl3"),
	kestrel: user("kestrel.sh", "h4nlqe3cxzu7vgbyjdo6wkrt"),
	birch: user("birch.tngl.sh", "y5ktcwj7oafmz2xhgrvl3pdn")
};

const repo = (
	owner: OrgTangledActorDefs.ProfileViewBasic,
	slug: string,
	id: string
): OrgTangledRepoDefs.RepoViewBasic => ({
	did: `did:plc:${id}`,
	slug,
	owner,
	createdAt: EVENT_AT
});

const repos = {
	core: repo(users.alice, "core", "ox7vldp2kgymwq4c3jzanrht"),
	spindle: repo(users.alice, "spindle", "jl3mbzwe6dqtgrxk5fhov7ya"),
	zap: repo(users.kestrel, "zap", "c2qahfnrvx7okt4mlwjgz6ye"),
	dotfiles: repo(users.juniper, "dotfiles", "t5gyxkoehz3dbcwrn7maq4lj"),
	lumen: repo(users.sage, "lumen", "v6dnoe3rzjgktmyq2wbhxc7a"),
	sprites: repo(users.pixel, "sprites", "m7rcqwgjthx5bklzad4yfo2n"),
	cloverDotfiles: repo(users.clover, "dotfiles", "fq2zkvyh6mxcjr3odwgt5anb"),
	kestrelSpindle: repo(users.kestrel, "spindle", "n3xbqcwh7krzlvgy5emotf2d"),
	wrenZap: repo(users.wren, "zap", "u4jgkdye2wvqmhto7zcxnr6s")
};

const item = (event: TimelineItem["event"]): TimelineItem => ({ event, eventAt: EVENT_AT });

const star = (
	actor: OrgTangledActorDefs.ProfileViewBasic,
	starred: OrgTangledRepoDefs.RepoViewBasic
) =>
	item({
		$type: "org.tangled.feed.getTimeline#starEvent",
		uri: `at://${actor.did}/org.tangled.feed.star/${starred.slug}`,
		cid: CID,
		actor,
		repo: starred
	});

const follow = (
	actor: OrgTangledActorDefs.ProfileViewBasic,
	subject: OrgTangledActorDefs.ProfileViewDetailed
) =>
	item({
		$type: "org.tangled.feed.getTimeline#followEvent",
		uri: `at://${actor.did}/org.tangled.graph.follow/${subject.handle}`,
		cid: CID,
		actor,
		subject
	});

const create = (
	created: OrgTangledRepoDefs.RepoViewBasic,
	source?: OrgTangledRepoDefs.RepoViewBasic
) =>
	item({
		$type: "org.tangled.feed.getTimeline#repoEvent",
		uri: `at://${created.owner.did}/sh.tangled.repo/${created.slug}`,
		cid: CID,
		repo: created,
		source
	});

export const timelineFeed: OrgTangledFeedGetTimeline.$output["feed"] = [
	star(users.juniper, repos.zap),
	create(repos.lumen),
	follow(users.fennel, users.alice),
	create(repos.cloverDotfiles, repos.dotfiles),
	star(users.wren, repos.core),
	follow(users.birch, users.sage),
	create(repos.sprites),
	create(repos.kestrelSpindle, repos.spindle),
	star(users.alice, repos.lumen),
	follow(users.juniper, users.pixel),
	create(repos.wrenZap, repos.zap)
];
