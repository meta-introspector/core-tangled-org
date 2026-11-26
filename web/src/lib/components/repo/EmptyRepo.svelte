<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { sshRemote } from "#lib/cloneUrl.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { count } from "#lib/api/count.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";

	interface Props {
		repo: GitRepoInfo;
		canPush: boolean;
		/**
		 * Overrides the SSH key lookup, for deterministic stories/tests or when preloaded.
		 * Left unset in real usage, in which case it's figured out from the API.
		 */
		hasSshKey?: boolean;
	}

	let { repo, canPush, hasSshKey }: Props = $props();

	const auth = getAuth();
	const remote = $derived(
		sshRemote(
			repo.knot,
			auth.currentUser?.handle,
			repo.repoDid ?? `${repo.ownerHandle}/${repo.name}`
		)
	);

	const resolvedBranch = $derived(repo.git.defaultBranch);

	// Only load on demand if hasSshKey was not provided
	const keyStatus = createLoad(async (): Promise<boolean | undefined> => {
		if (hasSshKey !== undefined) return hasSshKey;
		const did = auth.currentDid;
		const serviceUrl = auth.bobbinUrl;
		if (!canPush || !did) return undefined;
		try {
			const ctx = createBobbinClient({ serviceUrl });
			const result = await count(ctx, "org.tangled.publicKey.countKeys", did);
			return result.count > 0;
		} catch {
			return undefined;
		}
	});

	const hasKey = $derived(hasSshKey ?? keyStatus.data);
</script>

{#snippet step(n: number, text: Snippet)}
	<div class="flex items-center gap-xs">
		<StepMarker>{n}</StepMarker>
		<span class="min-w-0">{@render text()}</span>
	</div>
{/snippet}

{#snippet codeBlock(lines: string[])}
	<pre
		class="typography-monospace overflow-x-auto rounded-md bg-background-inset p-sm">{lines.join(
			"\n"
		)}</pre>
{/snippet}

{#if canPush}
	<div class="flex w-full place-content-center">
		<div class="flex w-fit max-w-full min-w-0 flex-col gap-lg px-md pt-md pb-xl">
			<div class="flex flex-col gap-xs">
				{#if hasKey === false}
					<p data-testid="emptyRepoKeyNote">
						You need an SSH key to push.
						<a
							href="https://git-scm.com/book/en/v2/Git-on-the-Server-Generating-Your-SSH-Public-Key"
							rel="noopener"
							class="underline">Generate an SSH key pair</a
						>, then
						<a href={resolve("/settings/keys/new")} class="underline"
							>add the public key to your account</a
						>.
					</p>
				{/if}
				<p data-testid="emptyRepoNote">This is an empty repository. You can either:</p>
			</div>
			{#snippet createNew()}
				Create a new repository on the command line
			{/snippet}
			{#snippet pushExisting()}
				Or push an existing repository from the command line
			{/snippet}
			<div class="flex flex-col gap-xs">
				{@render step(1, createNew)}
				{@render codeBlock([
					`echo "# ${repo.name}" >> README.md`,
					"git init",
					"git add README.md",
					'git commit -m "initial commit"',
					`git branch -M ${resolvedBranch}`,
					`git remote add origin ${remote}`,
					`git push -u origin ${resolvedBranch}`
				])}
			</div>
			<div class="flex flex-col gap-xs">
				{@render step(2, pushExisting)}
				{@render codeBlock([
					`git remote add origin ${remote}`,
					`git branch -M ${resolvedBranch}`,
					`git push -u origin ${resolvedBranch}`
				])}
			</div>
		</div>
	</div>
{:else}
	<p data-testid="emptyRepoNote" class="py-xl text-center text-foreground-subtle">
		This is an empty repository.
	</p>
{/if}
