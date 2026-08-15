<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { routePath } from "$lib/routes";
	import IssueForm from "$lib/components/repo/issues/IssueForm.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	const base = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/issues`);

	const markup = $derived({
		repo: `${data.repo.ownerHandle}/${data.repo.name}`,
		ref: data.repo.defaultBranch,
		host: page.url.host,
		camo: data.publicConfig?.camoEnabled
	});

	// there is no issue detail route yet, so a new issue goes back to the list
	const handleSaved = async () => {
		await goto(routePath(base));
	};

	const handleCancel = () => {
		void goto(routePath(base));
	};
</script>

<svelte:head>
	<title>New issue · {data.repo.ownerHandle}/{data.repo.name} · Tangled</title>
</svelte:head>

<TabPanel class="py-6">
	<h1 class="mb-4 typography-heading-4 text-foreground-default">Create a new issue</h1>
	<IssueForm
		{markup}
		repoDid={data.repo.repoDid ?? ""}
		onsaved={handleSaved}
		oncancel={handleCancel}
	/>
</TabPanel>
