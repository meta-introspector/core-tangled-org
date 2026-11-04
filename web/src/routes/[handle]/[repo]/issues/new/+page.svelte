<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import IssueForm from "#lib/components/repo/issues/IssueForm.svelte";
	import { Skeleton } from "skullet/svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import Card from "#lib/components/ui/Card.svelte";

	let { data } = $props();

	// no issue detail route yet, so land back on the list after creating
	const handleSaved = async () => {
		const repo = await data.repo;
		await goto(resolve(`/${repo.ownerHandle}/${repo.name}/issues` as "/"));
	};

	const handleCancel = async () => {
		const repo = await data.repo;
		void goto(resolve(`/${repo.ownerHandle}/${repo.name}/issues` as "/"));
	};
</script>

<Card class="flex flex-col gap-sm">
	<h1 class="typography-paragraph-large font-medium">Create a new issue</h1>
	<Skeleton
		data={data.repo}
		sample={chromeRepo}
		label="Loading issue form"
		errorMessage={rethrow}
	>
		{#snippet children(repo)}
			{@const markup = {
				repo: `${repo.ownerHandle}/${repo.name}`,
				ref: "main", // TODO: we don't need ref to render non-git markup
				host: page.url.host,
				camo: data.publicConfig?.camoEnabled
			}}
			<IssueForm
				{markup}
				repoDid={repo.repoDid ?? ""}
				knot={repo.knot}
				bobbinUrl={data.publicConfig?.bobbinUrl}
				onsaved={handleSaved}
				oncancel={handleCancel}
			/>
		{/snippet}
	</Skeleton>
</Card>
