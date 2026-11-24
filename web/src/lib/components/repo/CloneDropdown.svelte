<script lang="ts">
	import { page } from "$app/state";
	import Download from "$icon/download";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import { mobile } from "#lib/mobile.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { sshRemote } from "#lib/cloneUrl.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import { SCHEME_PREFIX, tryHostForKnot } from "#lib/api/_request.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import {
		archiveFormats,
		archiveUrl,
		defaultArchivePrefix,
		openPrivateArchive,
		type ArchiveFormat
	} from "#lib/api/archive.ts";
	import { didOf, knotOf } from "#lib/api/syntax.ts";

	interface Props {
		repo: RepoInfo;
		ref: string;
		bobbinUrl: string;
	}

	let { repo, ref, bobbinUrl }: Props = $props();
	const auth = getAuth();
	const viewerHandle = $derived(auth?.currentUser?.handle);
	const origin = $derived(page.url.origin);

	let permalink = $state(false);
	let sheetOpen = $state(false);

	const knotHost = $derived(tryHostForKnot(repo.knot.replace(SCHEME_PREFIX, "")));
	const httpsOrigin = $derived(repo.private ? knotHost && `https://${knotHost}` : origin);
	const httpsOwner = $derived(repo.private ? repo.ownerDid : repo.ownerHandle);
	const https = $derived(
		httpsOrigin
			? {
					label: "HTTPS",
					handle: `${httpsOrigin}/${httpsOwner}/${repo.name}`,
					perma: repo.repoDid ? `${httpsOrigin}/${repo.repoDid}` : null
				}
			: null
	);
	const urls = $derived(
		[
			https,
			{
				label: "SSH",
				handle: sshRemote(repo.knot, viewerHandle, `${repo.ownerHandle}/${repo.name}`),
				perma: repo.repoDid ? sshRemote(repo.knot, viewerHandle, repo.repoDid) : null
			}
		].filter((entry) => entry !== null)
	);

	const archiveParams = (format: ArchiveFormat) => ({
		ref,
		format,
		prefix: defaultArchivePrefix(repo.name, ref)
	});
	const download = createAction(async (format: ArchiveFormat) => {
		if (!auth?.agent || !repo.repoDid || !knotHost) return;
		await openPrivateArchive(auth.agent, knotOf(knotHost), {
			...archiveParams(format),
			repo: didOf(repo.repoDid)
		});
	});
</script>

{#snippet trigger()}
	<Download class={buttonIcon()} aria-hidden="true" />
	<span class="hidden md:inline">Code</span>
{/snippet}

{#snippet content()}
	<div class="flex items-center justify-between">
		<h3 class="typography-paragraph-small font-medium text-foreground-default">
			Clone this repository
		</h3>
		{#if repo.repoDid}
			<Checkbox
				bind:checked={permalink}
				class="typography-paragraph-small text-foreground-muted"
			>
				Use permalink
			</Checkbox>
		{/if}
	</div>

	{#each urls as entry (entry.label)}
		{@const value = permalink && entry.perma ? entry.perma : entry.handle}
		<div class="mt-md">
			<span class="mb-2xs block typography-paragraph-small font-medium text-foreground-muted"
				>{entry.label}</span
			>
			<div
				class="flex items-stretch divide-x divide-border-default rounded-md border border-border-default"
			>
				<span
					data-testid="cloneUrlValue"
					data-label={entry.label}
					class="flex-1 overflow-x-auto bg-background-inset px-sm py-xs typography-monospace-small whitespace-nowrap text-foreground-default select-all"
					>{value}</span
				>
				<CopyButton
					{value}
					label={`Copy ${entry.label} clone url`}
					title="Copy to clipboard"
					class="rounded-none px-sm py-xs text-foreground-subtle hover:text-foreground-default"
				/>
			</div>
		</div>
	{/each}

	<p class="mt-xs typography-paragraph-small text-foreground-subtle">
		For self-hosted knots, clone URLs may differ based on your setup.
	</p>

	{#if !repo.private || (auth?.agent && repo.repoDid && knotHost)}
		<ErrorAlert label={download.error} />
		<div class="mt-md flex gap-xs">
			{#each archiveFormats as format (format)}
				{@const label = format === "zip" ? ".zip" : format}
				{#if repo.private}
					<Button
						size="small"
						icon={Download}
						class="flex-1"
						disabled={download.loading}
						loading={download.args?.[0] === format}
						onclick={() => download.run(format)}
					>
						{label}
					</Button>
				{:else}
					<a
						data-testid="downloadArchiveLink"
						data-format={format}
						href={archiveUrl(bobbinUrl, {
							repo: repo.repoDid ?? "",
							...archiveParams(format)
						})}
						rel="external noopener noreferrer"
						class="flex flex-1 items-center justify-center gap-xs rounded-md border border-border-default px-xs py-1.5 typography-paragraph-small text-foreground-default no-underline hover:bg-background-subtle hover:no-underline"
					>
						<Download class="size-3.5" aria-hidden="true" />
						{label}
					</a>
				{/if}
			{/each}
		</div>
	{/if}
{/snippet}

{#if mobile.current}
	<Button
		variant="primary"
		aria-label="Clone this repository"
		aria-haspopup="dialog"
		aria-expanded={sheetOpen}
		onclick={() => (sheetOpen = true)}
	>
		{@render trigger()}
	</Button>
	<Modal drawer bind:open={sheetOpen}>
		<div>{@render content()}</div>
	</Modal>
{:else}
	<Dropdown
		variant="button"
		buttonVariant="primary"
		align="right"
		label="Clone this repository"
		menuClass="w-96 divide-y-0 p-md"
		{trigger}
	>
		{@render content()}
	</Dropdown>
{/if}
