<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import { sampleComments } from "$fixtures/comments";
	import PullViewRoute from "./+page.svelte";

	type PullViewRouteData = ComponentProps<typeof PullViewRoute>["data"];

	const subjects = [
		"mark notifications read on visit",
		"move mention parsing",
		"fan out mention notifications",
		"remove unread toggle",
		"fix notification links",
		"load notifications from deliberi",
		"ingest pull state collections",
		"update hydrant filters",
		"add subscription lookups",
		"watch notification preferences"
	];
	const commits = subjects.map((subject, index) => {
		const prefix = index.toString(16).repeat(8);
		const hash = `${prefix}0123456789abcdef0123456789abcdef`.slice(0, 40);
		return {
			hash,
			shortHash: hash.slice(0, 8),
			subject,
			body: "",
			authorName: index % 2 === 0 ? "anirudh" : "oppi",
			authorEmail: index % 2 === 0 ? "anirudh@example.test" : "oppi@example.test",
			when: `2026-08-${String(18 - index).padStart(2, "0")}T12:00:00Z`,
			changeId: `I${hash.slice(0, 12)}`,
			commentCount: index === 0 ? 1 : 0
		};
	});

	const base = "ffffffffffffffffffffffffffffffffffffffff";
	const head = commits[0]!.hash;
	const loaded = {
		publicConfig: {
			bobbinUrl: "https://bobbin.example.test",
			knotMirrorUrl: "https://mirror.example.test"
		},
		counts: { stars: 128, issues: 12, pulls: 7, forks: 19 },
		repo: {
			uri: "at://did:plc:tangled/sh.tangled.repo.repo/3abc",
			rkey: "3abc",
			name: "core",
			ownerDid: "did:plc:tangled",
			ownerHandle: "tangled.org",
			repoDid: "did:plc:core",
			knot: "knot.example.test",
			defaultBranch: Promise.resolve("main")
		},
		uri: "at://did:plc:alice/sh.tangled.repo.pull/3mreview",
		sourceRepoDid: "did:plc:alice-core",
		markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
		pull: {
			uri: "at://did:plc:alice/sh.tangled.repo.pull/3mreview",
			cid: "bafyreib2rxk3rh6kzwq6yhkp6bd4vjxj3xj2xj2xj2xj2xj2xj2xj2xj2",
			rkey: "3mreview",
			title: "web: wire up notifs ui",
			body: "",
			bodyHtml: null,
			state: "open" as const,
			createdAt: "2026-08-18T12:00:00Z",
			targetBranch: "sv-fe",
			author: {
				did: "did:plc:anirudh",
				handle: "anirudh.fi"
			},
			repo: {
				did: "did:plc:core",
				slug: "core",
				createdAt: "2025-01-01T00:00:00Z",
				owner: { did: "did:plc:tangled", handle: "tangled.org" }
			},
			source: {
				branch: "feature/loading-skeletons",
				repo: {
					did: "did:plc:alice-core",
					slug: "core",
					createdAt: "2026-01-01T00:00:00Z",
					owner: { did: "did:plc:alice", handle: "alice.pds.tngl.boltless.dev" }
				}
			},
			versions: [{ base, head, createdAt: "2026-08-18T12:00:00Z" }]
		},
		commits,
		comments: [sampleComments.byjp, sampleComments.cam],
		view: { mode: "diff" as const, version: 0, base, head }
	};
	const data = {
		...loaded,
		page: Promise.resolve(loaded)
	} as unknown as PullViewRouteData;

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullViewPage",
		component: PullViewRoute,
		tags: ["autodocs"],
		args: { data },
		parameters: { layout: "fullscreen" }
	});
</script>

<Story name="Skeleton fixture" parameters={{ auth: false }} />

<Story
	name="Pending"
	args={{ data: { ...data, page: new Promise(() => {}) } }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector(".bone-pulse")).not.toBeNull();
	}}
/>
