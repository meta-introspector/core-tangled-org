<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineToolbar from "#lib/components/repo/pipelines/PipelineToolbar.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineToolbar",
		component: PipelineToolbar,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			filter: "all"
		}
	});
</script>

<Story name="All" />
<Story name="Push" args={{ filter: "push" }} />
<Story name="Pull request" args={{ filter: "pull_request" }} />
