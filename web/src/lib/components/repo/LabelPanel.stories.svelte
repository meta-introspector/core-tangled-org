<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import LabelPanel, { type Label } from "$lib/components/repo/LabelPanel.svelte";

	const labels: Label[] = [
		{ name: "enhancement", color: "#a5d8ff" },
		{ name: "bugfix", color: "#ffc9c9" },
		{ name: "svelte", color: "#ff8787" },
		{ name: "js", color: "#ffe066" },
		{ name: "fe", color: "#b2f2bb" },
		{ name: "api", color: "#99e9f2" },
		{ name: "pipelines", color: "#d0bfff" },
		{ name: "workflows", color: "#eebefa" }
	];

	const linked: Label[] = labels.map((label) => ({
		...label,
		href: `${resolve("/[handle]/[repo]/pulls", {
			handle: "eti.tangled.org",
			repo: "core"
		})}?label=${encodeURIComponent(label.name)}` as ResolvedPathname
	}));

	const assignee = { did: "did:plc:xasnlahkri4ewmbuzly2rlc5", handle: "eti.tangled.org" };

	const participants = [
		{ did: "did:plc:xasnlahkri4ewmbuzly2rlc5", handle: "eti.tangled.org" },
		{ did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "joshka.net" },
		{ handle: "icyphox.sh" }
	];

	const uri = "at://did:plc:xasnlahkri4ewmbuzly2rlc5/sh.tangled.repo.pull/3mssfypxhvk2g";

	const { Story } = defineMeta({
		title: "Repo/LabelPanel",
		component: LabelPanel,
		tags: ["autodocs"],
		args: {
			uri
		}
	});
</script>

<script lang="ts">
	let pickedNames = $state(linked.map((label) => label.name));
	let pickedAssignee = $state(assignee.did);
</script>

<Story name="Full">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<LabelPanel {...args} labels={linked} {assignee} {participants} />
		</div>
	{/snippet}
</Story>

<Story name="Empty">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<LabelPanel {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Without label links">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<LabelPanel {...args} {labels} {assignee} {participants} />
		</div>
	{/snippet}
</Story>

<Story name="Editable">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<LabelPanel
				{...args}
				canEdit
				labels={linked.filter((label) => pickedNames.includes(label.name))}
				allLabels={linked}
				assignee={participants.find((person) => person.did === pickedAssignee)}
				assigneeOptions={participants}
				{participants}
				onLabelsChange={(names) => (pickedNames = names)}
				onAssigneeChange={(did) => (pickedAssignee = did)}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Vertical">
	{#snippet template(args)}
		<div class="w-64 bg-background-default p-4">
			<LabelPanel {...args} direction="vertical" labels={linked} {assignee} {participants} />
		</div>
	{/snippet}
</Story>
