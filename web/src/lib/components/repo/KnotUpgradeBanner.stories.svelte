<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import KnotUpgradeBanner from "$lib/components/repo/KnotUpgradeBanner.svelte";

	const { Story } = defineMeta({
		title: "Repo/KnotUpgradeBanner",
		component: KnotUpgradeBanner,
		tags: ["autodocs"]
	});
</script>

<Story name="Liar knot" args={{ reason: "liar-knot", knot: "knot1.tangled.sh" }} />
