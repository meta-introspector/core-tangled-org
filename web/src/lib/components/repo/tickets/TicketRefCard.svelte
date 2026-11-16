<script lang="ts">
	import { resolve } from "$app/paths";
	import type { TicketRefView } from "#lib/api/ticketRef.ts";
	import DiffStatPill from "#lib/components/repo/DiffStatPill.svelte";
	import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import User from "#lib/components/ui/User.svelte";
	import MessageSquare from "$icon/message-square";
	import { formatCount, plural } from "#lib/format.ts";

	interface Props {
		ref: TicketRefView;
		href: string;
		label: string;
	}

	let { ref, href, label }: Props = $props();
</script>

<a
	href={resolve(href as "/")}
	data-testid="ticketRefCard"
	class="flex w-full max-w-150 min-w-0 flex-col gap-xs rounded-sm bg-background-default p-sm text-foreground-default no-underline transition-colors hover:bg-background-subtle"
>
	<span class="flex min-w-0 items-center gap-2.5">
		<TicketStatePill isPull={ref.isPull} state={ref.state} tone="subtle" class="shrink-0" />
		<span class="min-w-0 truncate typography-paragraph-large">
			{#if ref.title.trim()}
				{ref.title}
			{:else}
				<span class="text-foreground-subtle italic">No title supplied</span>
			{/if}
		</span>
		<span class="shrink-0 typography-paragraph-large text-foreground-muted">{label}</span>
	</span>
	{#if ref.excerpt}
		<span class="line-clamp-2 typography-paragraph-regular text-foreground-muted">
			{ref.excerpt}
		</span>
	{/if}
	<span class="flex min-w-0 items-center justify-between gap-sm">
		<span class="flex min-w-0 items-center gap-sm">
			<User
				handle={ref.author.handle}
				did={ref.author.did}
				avatarCid={ref.author.avatarCid}
			/>
			<TimeAgo
				value={ref.createdAt}
				variant="full"
				class="shrink-0 typography-paragraph-regular whitespace-nowrap text-foreground-muted"
			/>
		</span>
		<span class="flex min-w-0 items-center gap-sm max-sm:hidden">
			{#if ref.stat}
				<DiffStatPill stat={ref.stat} size="small" class="shrink-0" />
			{/if}
			{#if ref.labels.length > 0}
				<span class="flex min-w-0 items-center gap-2xs overflow-hidden">
					{#each ref.labels as name (name)}
						<Tag color="inset" class="shrink-0">{name}</Tag>
					{/each}
				</span>
			{/if}
			<span
				class="flex shrink-0 items-center gap-2xs typography-paragraph-regular text-foreground-muted"
			>
				{formatCount(ref.commentCount)}
				<MessageSquare class="size-3" aria-hidden="true" />
				<span class="sr-only">{plural(ref.commentCount, "comment", "comments")}</span>
			</span>
		</span>
	</span>
</a>
