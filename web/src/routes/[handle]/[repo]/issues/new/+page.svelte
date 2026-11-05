<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import IssueForm from "#lib/components/repo/issues/IssueForm.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { Skeleton } from "skullet/svelte";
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
	<Pending>
		{#snippet skeleton()}
			<Skeleton loading>
				<IssueForm
					markup={{ repo: "", ref: "main", host: page.url.host }}
					repoDid=""
					knot=""
					oncancel={handleCancel}
				/>
			</Skeleton>
		{/snippet}
		{@const repo = await data.repo}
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
	</Pending>
</Card>
