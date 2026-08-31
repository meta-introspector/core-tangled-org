<script lang="ts">
	import type { Snippet } from "svelte";
	import TicketStatePill from "./TicketStatePill.svelte";
	import User from "$lib/components/ui/User.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";

	interface Props {
		isPull?: boolean;
		state: "open" | "closed" | "merged";
		authorHandle?: string;
		authorDid: string;
		createdAt: string;
		targetBranch?: string;
		extraInfo?: Snippet;
	}

	let {
		isPull = false,
		state,
		authorHandle,
		authorDid,
		createdAt,
		targetBranch,
		extraInfo
	}: Props = $props();
</script>

<div class="flex flex-wrap items-center gap-x-1 gap-y-1.5 text-foreground-muted">
	<TicketStatePill {isPull} {state} />

	<span class="ml-1 flex items-center gap-1">
		opened by
		<User handle={authorHandle} did={authorDid} link />
	</span>

	<span class="before:mr-1 before:content-['·']">
		<TimeAgo value={createdAt} />
	</span>

	{#if targetBranch}
		<span class="ml-1">
			targeting <Tag>{targetBranch}</Tag>
		</span>
	{/if}

	{#if extraInfo}
		{@render extraInfo()}
	{/if}
</div>
