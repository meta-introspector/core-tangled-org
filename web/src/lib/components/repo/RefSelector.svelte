<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import CompareIcon from "$icon/compare";
	import MagnifyingGlassCode from "$icon/magnifying-glass-code";
	import { branchOptions } from "#lib/components/repo/branchOptions.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Select from "#lib/components/ui/Select.svelte";
	import type { SelectOption } from "#lib/components/ui/selectField.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		current: string;
		branches?: string[];
		tags?: string[];
		defaultBranch: string;
		search?: boolean;
	}

	let {
		ownerHandle,
		repoName,
		current,
		branches,
		tags,
		defaultBranch,
		search = false
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const iconLink =
		"flex items-center rounded-md border border-border-default px-xs text-foreground-muted no-underline hover:bg-background-subtle hover:no-underline";

	const options = $derived<SelectOption[]>([
		...(branches
			? branchOptions(branches, defaultBranch, "Branches")
			: [{ value: "Branches unavailable", disabled: true, group: "Branches" }]),
		...(tags?.length
			? tags.map((tag) => ({ value: tag, group: "Tags" }))
			: [
					{
						value: tags ? "No tags found" : "Tags unavailable",
						disabled: true,
						group: "Tags"
					}
				])
	]);

	const onSelect = (value: string) => {
		if (value === current) return;
		void goto(resolve(`${base}/tree/${encodeURIComponent(value)}` as "/"));
	};
</script>

<div class="flex w-full min-w-0 items-stretch gap-xs md:w-auto md:flex-1">
	<div class="min-w-0 flex-1 sm:max-w-64">
		<!-- the ref lives in the url so navigation updates it, no two way binding -->
		<Select
			rich
			deferOptions
			{options}
			value={current}
			{onSelect}
			label="Switch branch or tag"
			searchPlaceholder="Find a branch or tag…"
			emptyLabel="No branch or tag matches"
			class="md:min-w-48"
		>
			{#snippet footer()}
				<div class="flex items-center gap-xs px-xs py-1.5">
					<Button variant="ghost" size="small" href={resolve(`${base}/branches` as "/")}
						>View all branches</Button
					>
					<Button variant="ghost" size="small" href={resolve(`${base}/tags` as "/")}
						>View all tags</Button
					>
				</div>
			{/snippet}
		</Select>
	</div>
	<a
		href={resolve(`${base}/compare?base=${encodeURIComponent(current)}` as "/")}
		class={iconLink}
		title="Compare branches or tags"
		aria-label="Compare branches or tags"
	>
		<CompareIcon class="size-3.5" aria-hidden="true" />
	</a>
	{#if search}
		<a
			href={resolve(`${base}/search` as "/")}
			class="{iconLink} md:hidden"
			title="Search this repository"
			aria-label="Search this repository"
		>
			<MagnifyingGlassCode class="size-3.5" aria-hidden="true" />
		</a>
	{/if}
</div>
