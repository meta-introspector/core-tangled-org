<script lang="ts">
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

	interface Props {
		candidates?: MemberCandidate[];
		excludeDids?: string[];
		onInvite: (members: MemberCandidate[]) => void;
	}

	let { candidates = memberCandidates, excludeDids = [], onInvite }: Props = $props();

	let query = $state("");
	let selected = $state<string[]>([]);
	let anchor = $state<number | null>(null);

	const pool = $derived(candidates.filter((person) => !excludeDids.includes(person.did)));
	const results = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		if (!needle) return pool;
		return pool.filter((person) => person.handle.toLowerCase().includes(needle));
	});

	const pending = $derived(pool.filter((person) => selected.includes(person.did)));

	const reasonLabel = { vouched: "Vouched", interacted: "Interacted" };

	const apply = (dids: string[], add: boolean) => {
		selected = add
			? [...new Set([...selected, ...dids])]
			: selected.filter((entry) => !dids.includes(entry));
	};

	const pick = (event: MouseEvent & { currentTarget: HTMLInputElement }, index: number) => {
		const add = event.currentTarget.checked;
		if (event.shiftKey && anchor !== null) {
			const start = Math.min(anchor, index);
			const end = Math.max(anchor, index);
			apply(
				results.slice(start, end + 1).map((person) => person.did),
				add
			);
			return;
		}
		apply([results[index].did], add);
		if (!(event.metaKey || event.ctrlKey)) anchor = index;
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

	<p class="typography-paragraph-mini text-foreground-muted">
		{query.trim()
			? "People matching your search."
			: "People you vouched for or interacted with."} Hold shift to pick a range, or cmd to pick
		one at a time.
	</p>

	<div
		class="flex max-h-80 min-h-0 flex-col overflow-y-auto rounded-sm border border-border-default"
	>
		{#if results.length === 0}
			<EmptyState size="inline" message="No one matches that search." class="px-3 py-4" />
		{:else}
			<ul class="flex flex-col divide-y divide-border-default">
				{#each results as person, index (person.did)}
					<li>
						<Checkbox
							class="w-full gap-3 px-3 py-2 select-none hover:bg-background-inset [&>span:last-child]:min-w-0 [&>span:last-child]:flex-1"
							checked={selected.includes(person.did)}
							onclick={(event) => pick(event, index)}
						>
							<span class="flex min-w-0 items-center justify-between gap-3">
								<User handle={person.handle} did={person.did} size="regular" />
								<Tag color="gray" size="small">{reasonLabel[person.reason]}</Tag>
							</span>
						</Checkbox>
					</li>
				{/each}
			</ul>
		{/if}

		{#if pending.length > 0}
			<div
				class="sticky bottom-0 mt-auto flex items-center gap-3 border-t border-border-default bg-background-default px-3 py-2"
			>
				<ul class="flex min-w-0 flex-1 items-center gap-2 overflow-x-auto">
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
