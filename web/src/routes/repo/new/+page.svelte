<script lang="ts">
	import BookPlus from "$icon/book-plus";
	import { createRepo } from "$lib/api/repoCreate";
	import RepoCreationForm, {
		type RepoCreationSubmit
	} from "$lib/components/repo/RepoCreationForm.svelte";

	let { data } = $props();

	const submit: RepoCreationSubmit = (values, { user, agent }) =>
		createRepo(agent, data.publicConfig.bobbinUrl, {
			ownerDid: user.did,
			ownerHandle: user.handle,
			...values
		});
</script>

<svelte:head>
	<title>New repository &middot; Tangled</title>
</svelte:head>

<div class="mx-auto w-full max-w-2xl px-4 py-12">
	<div class="px-6 py-2">
		<h1 class="typography-heading-4 font-bold text-foreground-default">
			Create a new repository
		</h1>
		<p class="mb-1 typography-paragraph-small text-foreground-subtle">
			Repositories contain a project's files and version history. All repositories are
			publicly accessible.
		</p>
	</div>

	<div class="rounded-sm border border-border-default bg-background-default">
		<RepoCreationForm
			class="p-6"
			initial={{ name: "", description: "", defaultBranch: "main" }}
			knots={data.knots}
			spindles={data.spindles}
			submitLabel="Create repository"
			pendingLabel="Creating repository…"
			icon={BookPlus}
			{submit}
		/>
	</div>
</div>
