<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import KnotUpgradeTag from "#lib/components/repo/KnotUpgradeTag.svelte";

	const { Story } = defineMeta({
		title: "Repo/KnotUpgradeTag",
		component: KnotUpgradeTag,
		tags: ["autodocs"]
	});
</script>

<Story name="Foster knot" args={{ reason: "foster-knot", knot: "knot1.tangled.sh" }} />

<Story name="Unknown knot" args={{ reason: "foster-knot", knot: "" }} />

<Story name="Compact" asChild>
	<div class="flex w-20">
		<KnotUpgradeTag reason="foster-knot" knot="knot1.tangled.sh" />
	</div>
</Story>
