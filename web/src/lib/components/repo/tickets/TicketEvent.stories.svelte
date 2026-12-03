<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketEvent from "#lib/components/repo/tickets/TicketEvent.svelte";
	import type { TicketEvent as TicketEventData } from "#lib/components/repo/tickets/ticketEvents.ts";

	const mara = { did: "did:plc:mara", handle: "mara.dev" };
	const ayush = { did: "did:plc:ayush", handle: "naikaayush.com" };
	const createdAt = new Date(Date.now() - 14 * 24 * 60 * 60 * 1000).toISOString();

	const events: TicketEventData[] = [
		{ id: "1", actor: mara, createdAt, kind: "labeled", added: ["bug", "web"], removed: [] },
		{ id: "2", actor: mara, createdAt, kind: "labeled", added: ["appview"], removed: ["web"] },
		{ id: "3", actor: mara, createdAt, kind: "labeled", added: [], removed: ["web"] },
		{ id: "4", actor: mara, createdAt, kind: "assigned", assignee: ayush },
		{ id: "5", actor: mara, createdAt, kind: "unassigned", assignee: ayush },
		{
			id: "6",
			actor: ayush,
			createdAt,
			kind: "renamed",
			from: "issue URL for a PR shows not found",
			to: "redirect issue and PR URLs to the correct ticket type"
		},
		{
			id: "7",
			actor: ayush,
			createdAt,
			kind: "linked",
			pull: { number: "4631", title: "redirect mismatched ticket URLs", href: "/" }
		},
		{ id: "8", actor: ayush, createdAt, kind: "completed" },
		{ id: "9", actor: ayush, createdAt, kind: "closed" },
		{ id: "10", actor: ayush, createdAt, kind: "reopened" },
		{
			id: "11",
			actor: ayush,
			createdAt,
			kind: "referenced",
			commit: { sha: "9f3e1d2", href: "/" }
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketEvent",
		component: TicketEvent,
		tags: ["autodocs"],
		args: { event: events[0] }
	});
</script>

<Story name="Labels Added" />
<Story name="Labels Changed" args={{ event: events[1] }} />
<Story name="Labels Removed" args={{ event: events[2] }} />
<Story name="Assigned" args={{ event: events[3] }} />
<Story name="Unassigned" args={{ event: events[4] }} />
<Story name="Renamed" args={{ event: events[5] }} />
<Story name="Linked Pull" args={{ event: events[6] }} />
<Story name="Completed" args={{ event: events[7] }} />
<Story name="Closed" args={{ event: events[8] }} />
<Story name="Reopened" args={{ event: events[9] }} />
<Story name="Referenced In Commit" args={{ event: events[10] }} />
<Story name="Timeline" asChild>
	<div class="w-wide max-w-full">
		{#each events as event (event.id)}
			<TicketEvent {event} />
		{/each}
	</div>
</Story>
<Story name="Pull Discussion" asChild>
	<div class="flex flex-wrap items-start gap-lg">
		{#each [336, 448, 560, 800] as width (width)}
			<div class="border border-border-default bg-background-default" style:width="{width}px">
				<span class="px-xs typography-paragraph-mini text-foreground-subtle">{width}px</span
				>
				{#each events as event, index (event.id)}
					<TicketEvent {event} subject="pull" variant="discussion" first={index === 0} />
				{/each}
			</div>
		{/each}
	</div>
</Story>
<Story name="Pull Discussion Inactive Version" asChild>
	<div class="w-84 bg-background-default">
		{#each events as event, index (event.id)}
			<TicketEvent
				{event}
				subject="pull"
				variant="discussion"
				first={index === 0}
				active={false}
			/>
		{/each}
	</div>
</Story>
