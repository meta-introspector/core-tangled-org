<script lang="ts">
	import { diffFileName, type DiffFile, type DiffStat } from "$lib/api/diff";
	import { fileStats } from "$lib/api/rawdiff";
	import type { Snippet } from "svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import DiffFileCard from "$lib/components/repo/DiffFileCard.svelte";
	import DiffFileTree from "$lib/components/repo/DiffFileTree.svelte";
	import DiffTopbar from "$lib/components/repo/DiffTopbar.svelte";
	import { diffRowKey, toFileDiffMetadata } from "$lib/components/repo/fileDiff";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import type { BlameSource } from "$lib/components/repo/blame/request.svelte";
	import { encodePathSegments } from "$lib/components/repo/urls";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoDiffviewSkeletonFixture from "$lib/bones/repo-diffview--skeleton-fixture.bones.json";

	interface DiffBlameSource extends BlameSource {
		ref: string;
	}

	interface Props {
		files: DiffFile[];
		loading?: boolean;
		stat?: DiffStat;
		// side-by-side or stacked, persisted by the route in ?diff=
		diffStyle?: DiffStyle;
		// raw .patch/.diff targets, only present for full-hash refs
		downloadUrls?: { patch: string; diff: string };
		// blob route prefix for the per-file "view file" links, hidden when absent
		blobBase?: string;
		// server-prerendered shadow dom per row key, only for the initial ssr
		prerendered?: Record<string, string>;
		blameSource?: DiffBlameSource;
		// round/interdiff indicator slot in the topbar (pull pages)
		topbarCenter?: Snippet;
		// subscription-toggle slot at the topbar's far end (pull review panel)
		topbarActions?: Snippet;
		// review-button slot on each file header (pull pages)
		fileHeaderActions?: Snippet<[DiffFile]>;
	}

	let {
		files,
		stat,
		diffStyle = "unified",
		downloadUrls,
		blobBase,
		prerendered,
		blameSource,
		topbarCenter,
		topbarActions,
		fileHeaderActions,
		loading = false
	}: Props = $props();

	// one structured diff per text file, binary notes stay
	// interleaved in the original diff order
	const rows = $derived(
		files.map((file) => ({
			file,
			name: diffFileName(file),
			key: diffRowKey(file),
			stat: { ...fileStats(file), files_changed: 1 },
			fileDiff: file.is_binary ? undefined : toFileDiffMetadata(file),
			prerenderedHTML: file.is_binary ? undefined : prerendered?.[diffRowKey(file)],
			blobUrl:
				blobBase && file.name.new
					? `${blobBase}/${encodePathSegments(file.name.new)}`
					: undefined
		}))
	);

	// cards default to open
	let openStates = $state<Record<string, boolean>>({});
	const isOpen = (key: string) => openStates[key] ?? true;
	const allOpen = $derived(rows.every((row) => isOpen(row.key)));
	const setAll = (open: boolean) => {
		openStates = Object.fromEntries(rows.map((row) => [row.key, open]));
	};

	let filesOpen = $state(true);
	let blame = $state(false);
</script>

{#if loading}
	<Bones capture={repoDiffviewSkeletonFixture} />
{:else}
	<div class="flex flex-col">
		<DiffTopbar
			{stat}
			fileCount={files.length}
			{diffStyle}
			{downloadUrls}
			{filesOpen}
			onToggleFiles={rows.length > 0 ? () => (filesOpen = !filesOpen) : undefined}
			{allOpen}
			bind:blame
			showBlame={blameSource !== undefined && rows.some((row) => row.file.name.old !== "")}
			onSetAllOpen={setAll}
			center={topbarCenter}
			actions={topbarActions}
		/>

		<div class="flex grow gap-4">
			{#if rows.length > 0 && filesOpen}
				<aside
					class="sticky top-[calc(3rem+env(safe-area-inset-top))] hidden max-h-[calc(100vh-3rem-env(safe-area-inset-top))] w-fit max-w-60 shrink-0 overflow-y-auto md:block"
				>
					<section
						class="mx-auto min-h-full w-full overflow-x-auto rounded-sm border border-border-default bg-background-default px-6 py-2 typography-paragraph-regular"
					>
						<DiffFileTree files={rows.map((row) => ({ name: row.name }))} />
					</section>
				</aside>
			{/if}

			<div class="flex min-w-0 flex-1 flex-col gap-4">
				{#if rows.length === 0}
					<EmptyState
						size="inline"
						message="No differences found between the selected revisions."
						class="justify-center py-8"
					/>
				{/if}
				{#each rows as row (row.key)}
					<DiffFileCard
						file={row.file}
						name={row.name}
						stat={row.stat}
						fileDiff={row.fileDiff}
						prerenderedHTML={row.prerenderedHTML}
						{diffStyle}
						{blame}
						{blameSource}
						blamePath={row.file.name.old || undefined}
						blobUrl={row.blobUrl}
						bind:open={() => isOpen(row.key), (open) => (openStates[row.key] = open)}
						headerActions={fileHeaderActions}
					/>
				{/each}
			</div>
		</div>
	</div>
{/if}
