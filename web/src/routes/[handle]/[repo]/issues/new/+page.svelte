<script lang="ts">
	import PageHead from "$lib/components/seo/PageHead.svelte";
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import IssueForm from "$lib/components/repo/issues/IssueForm.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoIssuesIssueformCreate from "$lib/bones/repo-issues-issueform--create.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	let defaultBranch = $state("main");
	$effect(() => {
		void Promise.resolve(data.repo)
			.then((r) => r.defaultBranch)
			.then((b) => {
				defaultBranch = b;
			});
	});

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

<PageHead
	noindex
	title="New issue · {decodeURIComponent(page.params.handle ?? '')}/{decodeURIComponent(
		page.params.repo ?? ''
	)}"
/>

<TabPanel class="py-6">
	<h1 class="mb-4 typography-heading-4 text-foreground-default">Create a new issue</h1>
	<Pending>
		{#snippet skeleton()}
			<Bones capture={repoIssuesIssueformCreate} />
		{/snippet}
		{@const repo = await data.repo}
		{@const markup = {
			repo: `${repo.ownerHandle}/${repo.name}`,
			ref: defaultBranch,
			host: page.url.host,
			camo: data.publicConfig?.camoEnabled
		}}
		<IssueForm
			{markup}
			repoDid={repo.repoDid ?? ""}
			bobbinUrl={data.publicConfig?.bobbinUrl}
			onsaved={handleSaved}
			oncancel={handleCancel}
		/>
	</Pending>
</TabPanel>
