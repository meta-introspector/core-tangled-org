<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Meta from "#lib/components/seo/Meta.svelte";
	import BookPlus from "$icon/book-plus";
	import { createRepo } from "#lib/api/repoCreate.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import RepoCreationForm, {
		type RepoCreationSubmit
	} from "#lib/components/repo/RepoCreationForm.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	const canBePrivate = $derived(hasPrivateRepos(data));
	const submit: RepoCreationSubmit = (values, { user, agent }) =>
		createRepo(agent, data.publicConfig.bobbinUrl, {
			ownerDid: user.did,
			ownerHandle: user.handle,
			...values
		});
</script>

<Meta noindex title="New repository" />

<div class="mx-auto flex w-full max-w-medium flex-col gap-xl px-md py-4xl">
	<div class="flex flex-col gap-sm px-xl py-xs">
		<h1 class="typography-heading-4 font-bold text-foreground-default">
			Create a new repository
		</h1>
		<span>
			<p class="mb-2xs typography-paragraph-small text-foreground-subtle">
				Repositories contain a project's files and version history.{#if canBePrivate}
					A repository is public unless you make it private.
				{/if}
			</p>
			<p class="typography-paragraph-small text-foreground-subtle">
				You can also
				<a class="underline" href={resolve("/repo/migrate")}
					>migrate an existing repository</a
				> instead.
			</p>
		</span>
	</div>

	<Card padding="none">
		<RepoCreationForm
			class="p-xl"
			initial={{ name: "", description: "", defaultBranch: "main" }}
			delegationDid={data.publicConfig.delegationDid}
			ownerHandle={page.url.searchParams.get("owner") ?? undefined}
			{canBePrivate}
			submitLabel="Create repository"
			pendingLabel="Creating repository…"
			icon={BookPlus}
			{submit}
		/></Card
	>
</div>
