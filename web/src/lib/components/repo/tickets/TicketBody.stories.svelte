<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import type { TicketRefView } from "#lib/api/ticketRef.ts";
	import TicketBody from "#lib/components/repo/tickets/TicketBody.svelte";
	import { installFetch } from "#storybook/installFetch.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const sample = `I'd like a \`/trending\` view that shows more than the five repositories currently listed in the timeline sidebar.

- discover active projects
- understand what's happening

\`\`\`
curl https://tangled.org/trending
\`\`\``;

	const author = { did: "did:plc:alice", handle: "alice.tngl.sh" };

	const refViews: Record<string, TicketRefView> = {
		"4780": {
			isPull: false,
			state: "open",
			title: "Show more repositories on the trending page",
			excerpt:
				"The timeline sidebar lists five repositories. A dedicated page would help people discover active projects.",
			author,
			createdAt: "2026-11-10T09:12:00Z",
			labels: ["enhancement"],
			commentCount: 4
		},
		"4774": {
			isPull: true,
			state: "completed",
			title: "web: rank trending repositories by recent stars",
			excerpt: "Ranks repositories by stars received in the last seven days.",
			author,
			createdAt: "2026-11-08T16:40:00Z",
			labels: [],
			commentCount: 2,
			stat: { insertions: 182, deletions: 37 }
		}
	};

	const installRefFetch = () =>
		installFetch((url) => {
			const match = /\/ticket-ref\/([^/]+)$/.exec(url.pathname);
			if (!match) return undefined;
			const view = refViews[match[1]];
			return view ? Response.json(view) : new Response(null, { status: 404 });
		});

	const origin = typeof location === "undefined" ? "https://tangled.org" : location.origin;
	const host = typeof location === "undefined" ? "tangled.org" : location.host;

	const references = `This builds on #4780 and ships with ${origin}/tangled.org/core/pulls/4774 once the commits land.

The [ranking discussion](${origin}/tangled.org/core/issues/4780) covers why stars beat forks.`;

	const referenceMentions = [
		{
			$type: "org.tangled.markup.markdown#mentionRecord" as const,
			label: "4780",
			record: {
				uri: "at://did:plc:core/org.tangled.track.ticket/4780" as const,
				cid: "bafyticket"
			}
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketBody",
		component: TicketBody,
		tags: ["autodocs"],
		argTypes: {
			body: { control: "text" }
		},
		args: {
			body: sample,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" }
		}
	});
</script>

<Story name="Rendered" />

<Story name="Empty" args={{ body: "" }} />

<Story
	name="Ticket references"
	args={{
		body: references,
		mentions: referenceMentions,
		markup: { repo: "tangled.org/core", ref: "main", host }
	}}
	beforeEach={installRefFetch}
	play={async ({ canvas }: PlayContext) => {
		await waitFor(() => expect(canvas.getAllByTestId("ticketRefChip")).toHaveLength(1));
		await expect(canvas.getByTestId("ticketRefChip")).toHaveTextContent("#4780");
		const raw = canvas.getByRole("link", { name: `${origin}/tangled.org/core/pulls/4774` });
		await expect(canvas.getByRole("link", { name: "ranking discussion" })).toBeVisible();
		await expect(canvas.queryByTestId("ticketRefCard")).toBeNull();
		await userEvent.hover(raw);
		await waitFor(() =>
			expect(canvas.getByTestId("ticketRefCard")).toHaveTextContent(
				"web: rank trending repositories by recent stars"
			)
		);
	}}
/>
