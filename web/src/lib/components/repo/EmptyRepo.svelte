<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { sshRemote } from "#lib/cloneUrl.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { count } from "#lib/api/count.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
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
			return false;
		}
	});

	const ownerHasKey = $derived(hasSshKey !== undefined ? hasSshKey : keyStatus.data);
	const loadingKey = $derived(
		hasSshKey === undefined && (keyStatus.loading || keyStatus.data === undefined)
	);
</script>

{#snippet step(n: number, text: Snippet)}
	<div class="flex items-start gap-xs">
		<StepMarker>{n}</StepMarker>
		<div class="flex min-w-0 flex-col items-start gap-xs">{@render text()}</div>
	</div>
{/snippet}

{#snippet codeBlock(lines: string[])}
	<pre
		class="typography-monospace overflow-x-auto rounded-md bg-background-inset p-sm">{lines.join(
			"\n"
		)}</pre>
{/snippet}

{#if canPush}
	{#if loadingKey}
		<div class="pt-md pb-xl" aria-hidden="true"></div>
	{:else if ownerHasKey}
		<div class="flex w-full place-content-center">
			<div class="flex w-fit max-w-full min-w-0 flex-col gap-lg px-md pt-md pb-xl">
				<p data-testid="emptyRepoNote">This is an empty repository. You can either:</p>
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
		<div class="flex w-full place-content-center">
			<div class="flex w-fit max-w-full min-w-0 flex-col gap-md px-md pt-md pb-xl">
				<p data-testid="emptyRepoNote">This is an empty repository. To get started:</p>
				{#snippet generateKey()}
					<span>First, generate a new SSH key pair.</span>
					<Button
						href="https://git-scm.com/book/en/v2/Git-on-the-Server-Generating-Your-SSH-Public-Key"
						size="small"
					>
						How to generate a key
					</Button>
				{/snippet}
				{#snippet addKey()}
					<span>Then add the public key to your account.</span>
					<Button href={resolve("/settings/keys")} size="small">SSH key settings</Button>
				{/snippet}
				{#snippet configureRemote()}
					<span>
						Configure your remote to
						<code
							class="rounded-md bg-background-inset px-2xs typography-monospace-regular break-all"
							>{remote}</code
						>
					</span>
				{/snippet}
				{#snippet push()}
					<span>Push!</span>
				{/snippet}
				{@render step(1, generateKey)}
				{@render step(2, addKey)}
				{@render step(3, configureRemote)}
				{@render step(4, push)}
			</div>
		</div>
	{/if}
{:else}
	<p data-testid="emptyRepoNote" class="py-xl text-center text-foreground-subtle">
		This is an empty repository.
	</p>
{/if}
