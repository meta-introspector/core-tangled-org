<script lang="ts">
	import { resolve } from "$app/paths";
	import Box from "$icon/box";
	import Trash from "$icon/trash-2";
	import Upload from "$icon/upload";
	import { createAction } from "#lib/action.svelte.ts";
	import {
		deleteArtifact,
		uploadArtifact,
		MAX_ARTIFACT_BYTES,
		MAX_ARTIFACT_NAME_LENGTH,
		type ArtifactSummary
	} from "#lib/api/artifact.ts";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { formatBytes } from "#lib/api/blob.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { cobRefOf } from "#lib/api/cob.ts";
	import { knotFor } from "#lib/api/repo.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { formatDateTime, formatShortDate } from "#lib/format.ts";

	interface Props {
		artifacts: ArtifactSummary[];
		oid: string;
		base: string;
		repoDid?: string;
		knot?: string;
		canPush?: boolean;
	}

	let { artifacts, oid, base, repoDid, knot, canPush = false }: Props = $props();

	const auth = getAuth();

	let added = $state<ArtifactSummary[]>([]);
	let removed = $state<string[]>([]);
	const items = $derived(
		[...added, ...artifacts].filter((artifact) => !removed.includes(artifact.uri))
	);
	const writable = $derived(canPush && Boolean(repoDid && knot && auth.agent));

	let input = $state<HTMLInputElement>();
	let phase = $state<"uploading" | "indexing">();
	// the share of the file the knot has received, 0 to 1
	let sent = $state(0);

	const upload = createAction(async (file: File) => {
		const agent = auth.agent;
		if (!agent || !repoDid || !knot) return;
		if (file.size > MAX_ARTIFACT_BYTES) {
			throw new Error(
				`${file.name} is ${formatBytes(file.size)}, artifacts can be at most 50 MB.`
			);
		}
		if (file.name.length > MAX_ARTIFACT_NAME_LENGTH) {
			throw new Error(
				`The file name is too long, artifact names can be at most ${MAX_ARTIFACT_NAME_LENGTH} characters.`
			);
		}
		try {
			phase = "uploading";
			sent = 0;
			const created = await uploadArtifact(
				agent,
				knotFor(knot),
				didOf(repoDid),
				{ file, oid },
				(loaded, total) => (sent = loaded / total)
			);
			phase = "indexing";
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: created.uri, cid: created.cid });
			added = [created.summary, ...added];
		} finally {
			phase = undefined;
		}
	});

	const pick = (event: Event & { currentTarget: HTMLInputElement }) => {
		const file = event.currentTarget.files?.[0];
		event.currentTarget.value = "";
		if (file) void upload.run(file);
	};

	const remove = createAction(async (artifact: ArtifactSummary) => {
		const agent = auth.agent;
		if (!agent || !knot) return;
		await deleteArtifact(
			agent,
			knotFor(knot),
			cobRefOf({ uri: artifact.uri, cid: artifact.recordCid })
		);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitDeletedRecord(ctx, cobRefOf({ uri: artifact.uri, cid: artifact.recordCid }).uri);
		removed = [...removed, artifact.uri];
	});

	let confirmOpen = $state(false);
	let pending = $state<ArtifactSummary>();

	const confirmDelete = (artifact: ArtifactSummary) => {
		if (remove.loading) return;
		pending = artifact;
		confirmOpen = true;
	};

	const removePending = async () => {
		if (!pending) return;
		await remove.run(pending);
		if (!remove.error) confirmOpen = false;
	};

	const downloadHref = (artifact: ArtifactSummary) =>
		resolve(`${base}/artifacts/${rkeyFromUri(artifact.uri)}` as "/");
</script>

{#if items.length > 0 || writable}
	<div data-testid="tagArtifacts" class="flex flex-col gap-xs">
		<div class="flex min-h-2xl items-center justify-between gap-md">
			<span class="typography-paragraph-small font-medium text-foreground-muted"
				>Artifacts</span
			>
			{#if writable}
				<span class="flex items-center gap-sm">
					{#if phase}
						<span
							data-testid="artifactUploadPhase"
							class="typography-paragraph-small text-foreground-muted"
						>
							{phase === "uploading"
								? `Uploading to the knot, ${Math.round(sent * 100)}%`
								: "Waiting for the index"}
						</span>
						{#if phase === "uploading"}
							<span
								role="progressbar"
								aria-label="Upload progress"
								aria-valuemin={0}
								aria-valuemax={100}
								aria-valuenow={Math.round(sent * 100)}
								class="h-1 w-16 overflow-clip rounded-full bg-background-inset"
							>
								<span
									class="block h-full origin-left bg-foreground-default transition-transform duration-150 ease-out motion-reduce:transition-none"
									style:transform="scaleX({sent})"
								></span>
							</span>
						{/if}
					{/if}
					<input bind:this={input} type="file" class="hidden" onchange={pick} />
					<Button
						size="small"
						icon={Upload}
						loading={upload.loading}
						onclick={() => input?.click()}
					>
						Upload
					</Button>
				</span>
			{/if}
		</div>

		<ErrorAlert label={upload.error} />
		<ErrorAlert label={remove.error} />

		{#if items.length > 0}
			<SettingsList padding="small">
				{#each items as artifact (artifact.uri)}
					<SettingsRow>
						{#snippet label()}
							<!-- an inset hover so the row still reads as its own target inside a
							     tag card that is itself a clickable row -->
							<div
								class={clickableRow({
									class: "-mx-2xs flex min-w-0 flex-1 items-center gap-xs self-stretch rounded-sm px-2xs hover:bg-background-inset"
								})}
								{@attach rowLink}
							>
								<Box
									class="size-3.5 shrink-0 text-foreground-muted"
									aria-hidden="true"
								/>
								<RowLink
									data-testid="artifactDownload"
									href={downloadHref(artifact)}
									download={artifact.name}
									title={artifact.name}
									class="min-w-0 truncate">{artifact.name}</RowLink
								>
								<Separator variant="dot" class="shrink-0 text-foreground-subtle!" />
								<time
									datetime={artifact.createdAt}
									title={formatDateTime(artifact.createdAt)}
									class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted"
									>{formatShortDate(artifact.createdAt)}</time
								>
								<Separator variant="dot" class="shrink-0 text-foreground-subtle!" />
								<span
									class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted tabular-nums"
									>{formatBytes(artifact.size)}</span
								>
							</div>
						{/snippet}
						{#if writable && artifact.recordCid}
							<Button
								size="small"
								variant="danger"
								icon={Trash}
								loading={remove.loading && remove.args?.[0].uri === artifact.uri}
								onclick={() => confirmDelete(artifact)}
							>
								Delete
							</Button>
						{/if}
					</SettingsRow>
				{/each}
			</SettingsList>
		{:else}
			<span class="typography-paragraph-small text-foreground-muted">No artifacts yet</span>
		{/if}
	</div>

	<ConfirmModal
		bind:open={confirmOpen}
		title="Delete artifact?"
		description={pending ? `Are you sure you want to delete ${pending.name}?` : undefined}
		confirmLabel="Delete"
		loading={remove.loading}
		onconfirm={removePending}
	/>
{/if}
