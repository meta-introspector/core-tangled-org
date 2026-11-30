<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CommitsIcon from "$icon/commits";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";

	const { Story } = defineMeta({
		title: "Repo/PanelHeader",
		component: PanelHeader,
		tags: ["autodocs"],
		args: {
			title: "Commits",
			href: "/alice/tangled/commits/main",
			icon: CommitsIcon,
			count: 42
		}
	});
</script>

<Story name="With count" />
<Story name="Approximate count" args={{ title: "Branches", count: 100, approximate: true }} />
<Story name="Without count" args={{ title: "Files", count: undefined }} />
