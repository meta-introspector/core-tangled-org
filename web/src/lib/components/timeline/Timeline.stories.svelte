<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import { feed } from "#fixtures/timeline.ts";
	import Timeline from "#lib/components/timeline/Timeline.svelte";
	import type * as OrgTangledFeedGetTimeline from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	const { Story } = defineMeta({
		title: "Timeline/Timeline",
		component: Timeline,
		tags: ["autodocs"],
		args: { feed }
	});

	type Person = { handle: string; followers?: number; following?: number };
	type Repo = {
		owner: string;
		slug: string;
		description?: string;
		language?: string;
		stars?: number;
		issues?: number;
	};
	type Card =
		| { kind: "star"; actor: string; repo: Repo }
		| { kind: "create"; repo: Repo }
		| { kind: "follow"; actor: string; subjects: Person[] }
		| { kind: "followers"; actors: string[]; subject: Person };

	const cards: Card[] = [
		{
			kind: "star",
			actor: "software-siemav.tngl.sh",
			repo: {
				owner: "oppi.li",
				slug: "meridian",
				description: "web-browser for macOS built on gpui and servo",
				language: "Rust",
				stars: 89,
				issues: 3
			}
		},
		{
			kind: "follow",
			actor: "software-siemav.tngl.sh",
			subjects: [
				{ handle: "oppi.li", followers: 722, following: 193 },
				{ handle: "mitchellh.com", followers: 2100, following: 0 }
			]
		},
		{
			kind: "followers",
			actors: ["rmorrison.tngl.sh", "hugo.tngl.sh", "kuba.tngl.sh"],
			subject: { handle: "tangled.org", followers: 2600, following: 0 }
		},
		{
			kind: "create",
			repo: {
				owner: "dhawos.dev",
				slug: "site",
				description: "The code behind dhawos.dev",
				language: "JavaScript"
			}
		},
		{
			kind: "follow",
			actor: "andreijiroh.dev",
			subjects: [{ handle: "cassidyjames.com", followers: 17, following: 7 }]
		},
		{
			kind: "star",
			actor: "andreijiroh.dev",
			repo: {
				owner: "nalenz.org",
				slug: "sov",
				description:
					"Sovereign infrastructure from one typed specification: a server, its websites, DNS, git, backups and recovery",
				language: "Nix",
				stars: 1
			}
		},
		{
			kind: "star",
			actor: "lishaduck.dev",
			repo: { owner: "nibling.dev", slug: "typestrip", language: "JavaScript", stars: 5 }
		},
		{
			kind: "create",
			repo: {
				owner: "greyhoundforty.bsky.social",
				slug: "pvs-interactive-diagram",
				description:
					"Generates an interactive draw.io diagram of the IBM Power Virtual Server network topology.",
				language: "Python"
			}
		},
		{
			kind: "follow",
			actor: "andrey.nering.dev",
			subjects: [{ handle: "dunkirk.sh", followers: 23, following: 36 }]
		},
		{
			kind: "star",
			actor: "andrey.nering.dev",
			repo: {
				owner: "dunkirk.sh",
				slug: "slackline",
				description: "slack api for gleam",
				language: "Gleam",
				stars: 2
			}
		},
		{
			kind: "create",
			repo: {
				owner: "mcginleyr1.tngl.sh",
				slug: "ionmac",
				description: "Ion3 style window manager for macos",
				language: "Swift"
			}
		},
		{
			kind: "create",
			repo: {
				owner: "ijadux2.tngl.sh",
				slug: "kunai",
				description:
					"kunai: version control system built in zig and compatable with tangled.org :)"
			}
		}
	];

	const SKELETON_CARDS = 31;

	const skeletonFeed = (() => {
		const out: OrgTangledFeedGetTimeline.$output["feed"] = [];
		let minute = 0;
		const did = (handle: string, cycle: number) =>
			`did:plc:${handle.replace(/[^a-z0-9]/g, "").slice(0, 20)}${cycle}`;
		const profile = (handle: string, cycle: number) => ({ did: did(handle, cycle), handle });
		const repoView = (repo: Repo, cycle: number) => ({
			did: did(`${repo.owner}${repo.slug}`, cycle),
			slug: repo.slug,
			owner: profile(repo.owner, cycle),
			createdAt: "2026-11-01T10:00:00Z",
			description: repo.description,
			primaryLanguage: repo.language,
			starCount: repo.stars,
			openIssueCount: repo.issues
		});
		const push = (event: object) => {
			minute += 4;
			const eventAt = new Date(Date.UTC(2026, 10, 13, 12, 0) - minute * 60_000).toISOString();
			out.push({ event, eventAt } as (typeof out)[number]);
		};
		for (let n = 0; n < SKELETON_CARDS; n++) {
			const card = cards[n % cards.length]!;
			const cycle = Math.floor(n / cards.length);
			const uri = (actor: string, collection: string, i = 0) =>
				`at://${did(actor, cycle)}/${collection}/${n}x${i}`;
			const subjectView = (person: Person) => ({
				...profile(person.handle, cycle),
				followersCount: person.followers,
				followsCount: person.following
			});
			switch (card.kind) {
				case "star":
					push({
						$type: "org.tangled.feed.getTimeline#starEvent",
						cid: `bafyreistar${n}`,
						uri: uri(card.actor, "org.tangled.feed.star"),
						actor: profile(card.actor, cycle),
						repo: repoView(card.repo, cycle)
					});
					break;
				case "create":
					push({
						$type: "org.tangled.feed.getTimeline#repoEvent",
						cid: `bafyreirepo${n}`,
						uri: uri(card.repo.owner, "sh.tangled.repo"),
						repo: repoView(card.repo, cycle)
					});
					break;
				case "follow":
					card.subjects.forEach((person, i) =>
						push({
							$type: "org.tangled.feed.getTimeline#followEvent",
							cid: `bafyreifollow${n}x${i}`,
							uri: uri(card.actor, "org.tangled.graph.follow", i),
							actor: profile(card.actor, cycle),
							subject: subjectView(person)
						})
					);
					break;
				case "followers":
					card.actors.forEach((actor, i) =>
						push({
							$type: "org.tangled.feed.getTimeline#followEvent",
							cid: `bafyreifollowers${n}x${i}`,
							uri: uri(actor, "org.tangled.graph.follow", i),
							actor: profile(actor, cycle),
							subject: subjectView(card.subject)
						})
					);
					break;
			}
		}
		return out;
	})();
</script>

<Story name="Default" parameters={{ auth: true }}>
	{#snippet template(args)}
		<Timeline {...args} />
	{/snippet}
</Story>

<Story
	name="Empty"
	args={{ feed: [], emptyMessage: "No activity to show." }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("No activity to show.")).toBeInTheDocument();
	}}
/>

<Story
	name="Skeleton fixture"
	args={{ feed: skeletonFeed, signedIn: true }}
	parameters={{
		auth: true,
		bones: {
			class: "w-full max-w-150"
		}
	}}
>
	{#snippet template(args)}
		<Timeline {...args} />
	{/snippet}
</Story>
