<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullLabelPanel, {
		type PullLabel
	} from "$lib/components/repo/pulls/PullLabelPanel.svelte";

	const labels: PullLabel[] = [
		{ name: "enhancement", color: "#a5d8ff" },
		{ name: "bugfix", color: "#ffc9c9" },
		{ name: "svelte", color: "#ff8787" },
		{ name: "js", color: "#ffe066" },
		{ name: "fe", color: "#b2f2bb" },
		{ name: "api", color: "#99e9f2" },
		{ name: "pipelines", color: "#d0bfff" },
		{ name: "workflows", color: "#eebefa" }
	];

	const assignee = { did: "did:plc:xasnlahkri4ewmbuzly2rlc5", handle: "eti.tangled.org" };

	const participants = [
		{ did: "did:plc:xasnlahkri4ewmbuzly2rlc5", handle: "eti.tangled.org" },
		{ did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "joshka.net" },
		{ handle: "icyphox.sh" }
	];

	const uri = "at://did:plc:xasnlahkri4ewmbuzly2rlc5/sh.tangled.repo.pull/3mssfypxhvk2g";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullLabelPanel",
		component: PullLabelPanel,
		tags: ["autodocs"],
		args: {
			uri
		}
	});
</script>

<Story name="Full">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<PullLabelPanel {...args} {labels} {assignee} {participants} />
		</div>
	{/snippet}
</Story>

<Story name="Empty">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<PullLabelPanel {...args} />
		</div>
	{/snippet}
</Story>

<Story name="With editable labels">
	{#snippet template(args)}
		<div class="w-150 bg-background-default p-4">
			<PullLabelPanel {...args} {labels} onEditLabels={() => alert("edit labels")} />
		</div>
	{/snippet}
</Story>
