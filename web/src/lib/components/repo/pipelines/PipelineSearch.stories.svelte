<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineSearch from "$lib/components/repo/pipelines/PipelineSearch.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineSearch",
		component: PipelineSearch,
		tags: ["autodocs"],
		args: {
			filter: "all"
		}
	});
</script>

<Story name="Default" />
<Story name="Within a trigger tab" args={{ filter: "pull_request" }} />
