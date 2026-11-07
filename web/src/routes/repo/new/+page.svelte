<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Meta from "#lib/components/seo/Meta.svelte";
	import BookPlus from "$icon/book-plus";
	import Download from "$icon/download";
	import { createRepo } from "#lib/api/repoCreate.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import RepoCreationForm, {
		type RepoCreationSubmit
	} from "#lib/components/repo/RepoCreationForm.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	const submit: RepoCreationSubmit = (values, { user, agent, onStage }) =>
		createRepo(
			agent,
			data.publicConfig.bobbinUrl,
			{ ownerDid: user.did, ownerHandle: user.handle, ...values },
			onStage
		);
</script>

<Meta noindex title="New repository" />

<div class="mx-auto flex w-full max-w-medium flex-col gap-xl px-md py-4xl">
	<div class="flex flex-col gap-sm px-xl py-xs">
		<div class="flex flex-wrap items-center justify-between gap-sm">
			<h1 class="typography-heading-4 font-bold text-foreground-default">
				Create a new repository
			</h1>
			<Button size="small" icon={Download} href={resolve("/repo/migrate")}>
				Migrate a repository
			</Button>
		</div>
		<p class="typography-paragraph-small text-foreground-subtle">
			Repositories contain a project's files and version history. All repositories are
			publicly accessible.
		</p>
	</div>

	<Card padding="none">
		<RepoCreationForm
			class="p-xl"
			initial={{ name: "", description: "", defaultBranch: "main" }}
			delegationDid={data.publicConfig.delegationDid}
			ownerHandle={page.url.searchParams.get("owner") ?? undefined}
			submitLabel="Create repository"
			pendingLabel="Creating repository…"
			icon={BookPlus}
			{submit}
		/></Card
	>
</div>
