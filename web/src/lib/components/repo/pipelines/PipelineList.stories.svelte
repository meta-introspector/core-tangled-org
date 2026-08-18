<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StoryAuthProvider from "../../../../../.storybook/StoryAuthProvider.svelte";
	import PipelineList from "./PipelineList.svelte";
	import { pipelines } from "./mock";

	const ownerDid = "did:plc:owner";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineList",
		component: PipelineList,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			ownerDid,
			repoName: "core",
			pipelines
		}
	});
</script>

<Story name="Default" asChild>
	<StoryAuthProvider>
		<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" {pipelines} />
	</StoryAuthProvider>
</Story>
<!-- no runs at all: the setup steps -->
<Story name="Empty" asChild>
	<StoryAuthProvider initial={{ did: ownerDid, handle: "tangled.org" }}>
		<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
	</StoryAuthProvider>
</Story>
<Story name="Empty visitor" asChild>
	<StoryAuthProvider>
		<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
	</StoryAuthProvider>
</Story>
<!-- runs exist, none match the trigger filter -->
<Story name="Filtered out" asChild>
	<StoryAuthProvider>
		<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} filtered />
	</StoryAuthProvider>
</Story>
