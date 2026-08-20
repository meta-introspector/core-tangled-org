<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PipelineList from "./PipelineList.svelte";
	import { pipelines } from "$fixtures/pipelines";

	const ownerDid = "did:plc:owner";

	const owner = { auth: { accounts: [{ did: ownerDid, handle: "tangled.org" }] } };

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineList",
		component: PipelineList,
		tags: ["autodocs"],
		parameters: { auth: false },
		args: {
			ownerHandle: "tangled.org",
			ownerDid,
			repoName: "core",
			pipelines
		}
	});
</script>

<Story name="Default" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" {pipelines} />
</Story>
<!-- no runs at all: the setup steps -->
<Story name="Empty" asChild parameters={owner}>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
</Story>
<Story name="Empty visitor" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
</Story>
<!-- runs exist, none match the trigger filter -->
<Story name="Filtered out" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} filtered />
</Story>
