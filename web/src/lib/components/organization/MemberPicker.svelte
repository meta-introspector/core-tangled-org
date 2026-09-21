<script lang="ts">
	import { on } from "svelte/events";
	import Button from "$lib/components/ui/Button.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import User from "$lib/components/ui/User.svelte";
	import {
		memberCandidates,
		type MemberCandidate
	} from "$lib/components/profile/organization/mock";
	import ArrowRight from "$icon/arrow-right";
	import Search from "$icon/search";
	import Shield from "$icon/shield";
	import MousePointerClick from "$icon/mouse-pointer-click";

	interface Props {
		candidates?: MemberCandidate[];
		excludeDids?: string[];
		onInvite: (members: MemberCandidate[]) => void;
	}

	let { candidates = memberCandidates, excludeDids = [], onInvite }: Props = $props();

	let query = $state("");
	let selected = $state<string[]>([]);
	let anchor = $state<string | null>(null);

	const pool = $derived(candidates.filter((person) => !excludeDids.includes(person.did)));
	const results = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		if (!needle) return pool;
		return pool.filter((person) => person.handle.toLowerCase().includes(needle));
	});

	const pending = $derived(pool.filter((person) => selected.includes(person.did)));

	const reasonLabel = { vouched: "Vouched", interacted: "Interacted" };

	const pick = (event: MouseEvent, index: number) => {
		const did = results[index].did;
		const anchorIndex = results.findIndex((person) => person.did === anchor);
		if (event.shiftKey) {
			const start = anchorIndex === -1 ? index : anchorIndex;
			const range = results
				.slice(Math.min(start, index), Math.max(start, index) + 1)
				.map((person) => person.did);
			selected = [
				...new Set([
					...selected.filter((entry) => !results.some((person) => person.did === entry)),
					...range
				])
			];
			if (anchorIndex === -1) anchor = did;
		} else if (event.metaKey || event.ctrlKey) {
			selected = selected.includes(did)
				? selected.filter((entry) => entry !== did)
				: [...selected, did];
			anchor = did;
		} else {
			selected = [did];
			anchor = did;
		}
	};

	const captureRowClick = (index: number) => (row: HTMLLIElement) => {
		const input = row.querySelector("input");
		if (!input) return;
		return on(
			row,
			"click",
			(event) => {
				if (event.target !== input) {
					event.preventDefault();
					input.focus();
				}
				pick(event, index);
				input.checked = selected.includes(results[index].did);
			},
			{ capture: true }
		);
	};

	const invite = () => {
		onInvite(pending);
		selected = [];
		anchor = null;
	};
</script>

<div class="flex min-h-0 w-full flex-col gap-3">
	<Input
		bind:value={query}
		iconLeft={Search}
		type="search"
		label="Search people by handle"
		placeholder="Search people by handle"
	/>

	<div
		class="flex max-h-80 min-h-0 flex-col overflow-y-auto rounded-sm border border-border-default"
	>
		{#if results.length === 0}
			<EmptyState size="inline" message="No one matches that search." class="px-3 py-4" />
		{:else}
			<ul class="flex flex-col">
				{#each results as person, index (person.did)}
					{@const isSelected = selected.includes(person.did)}
					{@const startsRange = isSelected && !selected.includes(results[index - 1]?.did)}
					{@const endsRange = isSelected && !selected.includes(results[index + 1]?.did)}
					<li class="relative" {@attach captureRowClick(index)}>
						{#if isSelected}
							<div
								class="pointer-events-none absolute inset-0 z-10 border-x border-border-default dark:border-border-strong"
								class:rounded-t={startsRange}
								class:border-t={startsRange}
								class:rounded-b={endsRange}
								class:border-b={endsRange}
							></div>
						{/if}
						<Checkbox
							class="w-full gap-3 px-3 py-2 select-none {isSelected
								? 'bg-background-subtle hover:bg-background-inset'
								: 'rounded-sm hover:bg-background-subtle'} {startsRange
								? 'rounded-t'
								: ''} {endsRange
								? 'rounded-b'
								: ''} [&>span:last-child]:min-w-0 [&>span:last-child]:flex-1"
							checked={isSelected}
							aria-label={person.handle}
						>
							<span class="flex min-w-0 items-center justify-between gap-3">
								<User handle={person.handle} did={person.did} size="regular" />
								<Tag
									color="gray"
									size="small"
									class="py-0.5"
									icon={person.reason === "vouched" ? Shield : MousePointerClick}
									>{reasonLabel[person.reason]}</Tag
								>
							</span>
						</Checkbox>
					</li>
				{/each}
			</ul>
		{/if}

		{#if pending.length > 0}
			<div
				class="sticky bottom-0 z-20 mt-auto flex items-center gap-3 border-t border-border-default bg-background-default px-3 py-2"
			>
				<ul class="flex min-w-0 flex-1 items-center gap-4 overflow-x-auto">
					{#each pending as person (person.did)}
						<li class="shrink-0">
							<User handle={person.handle} did={person.did} size="regular" />
						</li>
					{/each}
				</ul>
				<Button
					variant="primary"
					size="small"
					class="shrink-0"
					icon={ArrowRight}
					iconSide="right"
					onclick={invite}
				>
					Invite ({pending.length})
					{pending.length === 1 ? "member" : "members"}
				</Button>
			</div>
		{/if}
	</div>
</div>
