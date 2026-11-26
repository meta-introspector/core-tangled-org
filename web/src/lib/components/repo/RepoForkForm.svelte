<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import GitFork from "$icon/git-fork";
	import { createRepo } from "#lib/api/repoCreate.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import RepoCreationForm, {
		type RepoCreationSubmit
	} from "#lib/components/repo/RepoCreationForm.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	let {
		repo,
		bobbinUrl,
		delegationDid
	}: {
		repo: RepoInfo;
		bobbinUrl: string;
		delegationDid?: string;
	} = $props();

	const auth = getAuth();
	const submit: RepoCreationSubmit = async (values, { user, agent, controller, retryImport }) => {
		if (!repo.repoDid)
			throw new Error("This repository has no repo DID and can't be forked yet.");
		return createRepo(agent, bobbinUrl, {
			ownerDid: user.did,
			ownerHandle: user.handle,
			...values,
			forkOf: {
				did: repo.repoDid as Did,
				privateSource: repo.private
					? { knot: repo.knot, agent: () => auth.agentFor(controller.did) }
					: undefined
			},
			retryImport
		});
	};
</script>

<div class="mx-auto w-full max-w-medium px-md py-4xl">
	<div class="px-xl py-xs">
		<h1 class="flex flex-wrap items-center gap-xs typography-heading-4 text-foreground-default">
			<GitFork class="size-5 shrink-0" aria-hidden="true" />
			Fork
			<span class="min-w-0 font-normal wrap-anywhere">{repo.ownerHandle}/{repo.name}</span>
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
			privateSourceKnot={repo.private ? repo.knot : undefined}
			{delegationDid}
			submitLabel="Fork repository"
			pendingLabel="Forking repository…"
			icon={GitFork}
			{submit}
		/>
	</Card>
</div>
