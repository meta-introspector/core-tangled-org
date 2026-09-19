<script lang="ts">
	import GitFork from "$icon/git-fork";
	import { serviceUrlFor } from "$lib/api/_request";
	import { createRepo } from "$lib/api/repoCreate";
	import Card from "$lib/components/ui/Card.svelte";
	import RepoCreationForm, {
		type RepoCreationSubmit
	} from "$lib/components/repo/RepoCreationForm.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";

	let {
		repo,
		bobbinUrl,
		knots,
		spindles
	}: {
		repo: RepoInfo;
		bobbinUrl: string;
		knots: readonly string[] | Promise<readonly string[]>;
		spindles: readonly string[] | Promise<readonly string[]>;
	} = $props();

	const submit: RepoCreationSubmit = (values, { user, agent }) => {
		const sourceIdentifier = repo.repoDid ?? `${repo.ownerDid}/${repo.rkey}`;
		return createRepo(agent, bobbinUrl, {
			ownerDid: user.did,
			ownerHandle: user.handle,
			...values,
			name: values.name.toLowerCase(),
			source: {
				record: repo.repoDid ?? repo.uri,
				cloneUrl: `${serviceUrlFor(repo.knot)}/${sourceIdentifier}`
			}
		});
	};
</script>

<div class="mx-auto w-full max-w-medium px-md py-4xl">
	<div class="px-xl py-xs">
		<h1 class="flex flex-wrap items-center gap-xs typography-heading-4 text-foreground-default">
			<GitFork class="size-5 shrink-0" aria-hidden="true" />
			Fork
			<span class="font-normal">{repo.ownerHandle}/{repo.name}</span>
		</h1>
	</div>

	<Card padding="none" class="overflow-hidden">
		<div class="border-b border-border-default px-xl py-md typography-paragraph-small">
			<p class="font-medium text-foreground-default">A fork is a copy of a repository.</p>
			<p class="text-foreground-subtle">
				Forking gives you your own copy to work on independently.
			</p>
		</div>

		<RepoCreationForm
			class="p-xl"
			initial={{ name: repo.name, description: repo.description ?? "" }}
			{knots}
			{spindles}
			submitLabel="Fork repository"
			pendingLabel="Forking repository…"
			icon={GitFork}
			{submit}
		/>
	</Card>
</div>
