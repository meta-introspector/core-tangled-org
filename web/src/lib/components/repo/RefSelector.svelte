<script lang="ts">
	import { goto } from "$app/navigation";
	import { routePath } from "$lib/routes";
	import GitCompare from "$icon/git-compare";
	import Select from "$lib/components/ui/Select.svelte";
	import type { SelectOption } from "$lib/components/ui/selectField";

	interface Props {
		ownerHandle: string;
		repoName: string;
		current: string;
		branches: string[];
		tags: string[];
		defaultBranch?: string;
	}

	let { ownerHandle, repoName, current, branches, tags, defaultBranch }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);

	// the headings show no count. the knot limits how many refs it gives, so the length here
	// is the loaded count and not the repo total. the length also does not change with the
	// filter
	const options = $derived<SelectOption[]>([
		...branches.map((branch) => ({
			value: branch,
			hint: branch === defaultBranch ? "default" : undefined,
			group: "Branches"
		})),
		...(tags.length > 0
			? tags.map((tag) => ({ value: tag, group: "Tags" }))
			: [{ value: "No tags found", disabled: true, group: "Tags" }])
	]);

	const onSelect = (value: string) => {
		if (value === current) return;
		void goto(routePath(`${base}/tree/${encodeURIComponent(value)}`));
	};
</script>

<div class="flex min-w-0 flex-1 items-stretch gap-2">
	<div class="max-w-32 sm:max-w-64">
		<!-- the ref is in the url, so a navigation updates it. there is no two-way binding -->
		<Select
			rich
			{options}
			value={current}
			{onSelect}
			label="Switch branch or tag"
			searchPlaceholder="Find a branch or tag…"
			emptyLabel="No branch or tag matches"
			class="md:min-w-48"
		>
			{#snippet footer()}
				<div class="flex items-center gap-4 px-2 py-1.5">
					<a href={routePath(`${base}/branches`)}> View all branches </a>
					<a href={routePath(`${base}/tags`)}>View all tags</a>
				</div>
			{/snippet}
		</Select>
	</div>
	<a
		href={routePath(`${base}/compare?base=${encodeURIComponent(current)}`)}
		class="flex items-center rounded-sm border border-border-default px-2 text-foreground-muted no-underline hover:bg-background-subtle hover:no-underline"
		title="Compare branches or tags"
		aria-label="Compare branches or tags"
	>
		<GitCompare class="size-4" aria-hidden="true" />
	</a>
</div>
