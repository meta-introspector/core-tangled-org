<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Card from "#lib/components/ui/Card.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";

	const rows = [
		"Add a full trending repositories view",
		"Packfile push times out over the smart protocol",
		"Dark mode contrast on the issue label panel"
	];

	const { Story } = defineMeta({
		title: "UI/RoutePagination",
		component: RoutePagination,
		tags: ["autodocs"]
	});
</script>

<Story name="In list panel" asChild>
	<ListPanel>
		{#snippet toolbar()}
			<p class="typography-paragraph-small text-foreground-muted">Toolbar</p>
		{/snippet}
		<div class={listRows}>
			{#each rows as row (row)}
				<p class="p-sm typography-paragraph-regular">{row}</p>
			{/each}
		</div>
		<RoutePagination page={1} pageCount={12} class="p-sm" />
	</ListPanel>
</Story>

<Story name="In card" asChild>
	<Card class="flex flex-col gap-md">
		{#each rows as row (row)}
			<p class="typography-paragraph-regular">{row}</p>
		{/each}
		<RoutePagination page={1} pageCount={12} />
	</Card>
</Story>

<Story name="Below card" asChild>
	<Card>
		{#each rows as row (row)}
			<p class="typography-paragraph-regular">{row}</p>
		{/each}
	</Card>
	<RoutePagination page={5} pageCount={12} labels class="mt-md" />
</Story>
