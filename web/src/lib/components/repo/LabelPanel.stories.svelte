<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import LabelPanel, { type Label } from "$lib/components/repo/LabelPanel.svelte";

	const keyed = (label: Omit<Label, "key">): Label => ({ ...label, key: label.name });

	const labels: Label[] = [
		{ name: "enhancement", color: "#a5d8ff" },
		{ name: "bugfix", color: "#ffc9c9" },
		{ name: "svelte", color: "#ff8787" },
		{ name: "js", color: "#ffe066" },
		{ name: "fe", color: "#b2f2bb" },
		{ name: "api", color: "#99e9f2" },
		{ name: "pipelines", color: "#d0bfff" },
		{ name: "workflows", color: "#eebefa" }
	].map(keyed);

	const withLink = (label: Label): Label => ({
		...label,
		href: `${resolve("/[handle]/[repo]/pulls", {
			handle: "eti.tangled.org",
			repo: "core"
		})}?label=${encodeURIComponent(label.name)}` as ResolvedPathname
	});

	const linked: Label[] = labels.map(withLink);

	const many: Label[] = [
		...labels,
		{ name: "docs", color: "#c0eb75" },
		{ name: "infra", color: "#ffd8a8" },
		{ name: "knots", color: "#a5d8ff" },
		{ name: "spindle", color: "#fcc2d7" },
		{ name: "appview", color: "#bac8ff" }
	]
		.map(keyed)
		.map(withLink);

	const { Story } = defineMeta({
		title: "Repo/LabelPanel",
		component: LabelPanel,
		tags: ["autodocs"]
	});
</script>

<script lang="ts">
	let pickedNames = $state(linked.map((label) => label.name));
	let emptyPickedNames = $state<string[]>([]);
	let creatableLabels = $state<Label[]>([...linked]);
	let creatablePickedNames = $state<string[]>([]);
</script>

<Story name="Full">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel {...args} labels={linked} />
		</div>
	{/snippet}
</Story>

<Story name="Empty">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Without label links">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel {...args} {labels} />
		</div>
	{/snippet}
</Story>

<Story name="Overflowing">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel {...args} labels={many} />
		</div>
	{/snippet}
</Story>

<Story name="Editable">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel
				{...args}
				canEdit
				labels={linked.filter((label) => pickedNames.includes(label.name))}
				allLabels={linked}
				onLabelsChange={(names) => (pickedNames = names)}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Empty editable">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel
				{...args}
				canEdit
				labels={linked.filter((label) => emptyPickedNames.includes(label.name))}
				allLabels={linked}
				onLabelsChange={(names) => (emptyPickedNames = names)}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Creatable">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-md">
			<LabelPanel
				{...args}
				canEdit
				labels={creatableLabels.filter((label) =>
					creatablePickedNames.includes(label.name)
				)}
				allLabels={creatableLabels}
				onLabelsChange={(names) => (creatablePickedNames = names)}
				onCreateLabel={(name) => {
					creatableLabels = [
						...creatableLabels,
						withLink(keyed({ name, color: "#dee2e6" }))
					];
					creatablePickedNames = [...creatablePickedNames, name];
				}}
				settingsHref="/alice/repo/settings#labels"
			/>
		</div>
	{/snippet}
</Story>

<Story name="Vertical">
	{#snippet template(args)}
		<div class="w-64 bg-background-default p-md">
			<LabelPanel {...args} direction="vertical" labels={linked} />
		</div>
	{/snippet}
</Story>

<Story name="Vertical empty">
	{#snippet template(args)}
		<div class="w-64 bg-background-default p-md">
			<LabelPanel {...args} direction="vertical" />
		</div>
	{/snippet}
</Story>

<Story name="Vertical editable">
	{#snippet template(args)}
		<div class="w-64 bg-background-default p-md">
			<LabelPanel
				{...args}
				direction="vertical"
				canEdit
				labels={linked.filter((label) => pickedNames.includes(label.name))}
				allLabels={linked}
				onLabelsChange={(names) => (pickedNames = names)}
			/>
		</div>
	{/snippet}
</Story>
