<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import LabelPanel, { type Label } from "#lib/components/repo/LabelPanel.svelte";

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
			handle: "bob.tngl.sh",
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
	let narrowPickedNames = $state(linked.map((label) => label.name));
	let emptyPickedNames = $state<string[]>([]);
	let creatableLabels = $state<Label[]>([...linked]);
	let creatablePickedNames = $state<string[]>([]);
</script>

{#snippet frame(args: ComponentProps<typeof LabelPanel>, width = "w-150")}
	<div class="{width} bg-background-default p-md">
		<LabelPanel {...args} />
	</div>
{/snippet}

{#snippet template(args: ComponentProps<typeof LabelPanel>)}
	{@render frame(args)}
{/snippet}

{#snippet narrow(args: ComponentProps<typeof LabelPanel>)}
	{@render frame(args, "w-64")}
{/snippet}

<Story name="Full" args={{ labels: linked }} {template} />

<Story name="Empty" {template} />

<Story name="Without label links" args={{ labels }} {template} />

<Story name="Overflowing" args={{ labels: many }} {template} />

<Story name="Editable">
	{#snippet template(args)}
		{@render frame({
			...args,
			canEdit: true,
			labels: linked.filter((label) => pickedNames.includes(label.name)),
			allLabels: linked,
			onLabelsChange: (names) => (pickedNames = names)
		})}
	{/snippet}
</Story>

<Story name="Empty editable">
	{#snippet template(args)}
		{@render frame({
			...args,
			canEdit: true,
			labels: linked.filter((label) => emptyPickedNames.includes(label.name)),
			allLabels: linked,
			onLabelsChange: (names) => (emptyPickedNames = names)
		})}
	{/snippet}
</Story>

<Story name="Creatable">
	{#snippet template(args)}
		{@render frame({
			...args,
			canEdit: true,
			labels: creatableLabels.filter((label) => creatablePickedNames.includes(label.name)),
			allLabels: creatableLabels,
			onLabelsChange: (names) => (creatablePickedNames = names),
			onCreateLabel: (name) => {
				creatableLabels = [...creatableLabels, withLink(keyed({ name, color: "#dee2e6" }))];
				creatablePickedNames = [...creatablePickedNames, name];
			},
			settingsHref: "/alice/repo/settings#labels"
		})}
	{/snippet}
</Story>

<Story name="Narrow" args={{ labels: linked }} template={narrow} />

<Story name="Narrow empty" template={narrow} />

<Story name="Narrow editable">
	{#snippet template(args)}
		{@render frame(
			{
				...args,
				canEdit: true,
				labels: linked.filter((label) => narrowPickedNames.includes(label.name)),
				allLabels: linked,
				onLabelsChange: (names) => (narrowPickedNames = names)
			},
			"w-64"
		)}
	{/snippet}
</Story>
