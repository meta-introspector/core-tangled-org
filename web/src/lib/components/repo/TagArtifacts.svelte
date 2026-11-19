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
	import { cobTarget } from "#lib/api/repo.ts";
	import { createArtifactDownload } from "#lib/components/repo/artifactDownload.svelte.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { formatDateTime, formatShortDate } from "#lib/format.ts";

	interface Props {
		artifacts: ArtifactSummary[];
		oid: string;
		base: string;
		repoDid?: string;
		repo?: Pick<RepoInfo, "knot" | "private">;
		canPush?: boolean;
	}

	let { artifacts, oid, base, repoDid, repo, canPush = false }: Props = $props();

	const auth = getAuth();
	const download = createArtifactDownload(auth, () => repo && { ...repo, repoDid });

	let added = $state<ArtifactSummary[]>([]);
	let removed = $state<string[]>([]);
	const items = $derived(
		[...added, ...artifacts].filter((artifact) => !removed.includes(artifact.uri))
	);
	const writable = $derived(canPush && Boolean(repoDid && repo?.knot && auth.agent));

	let input = $state<HTMLInputElement>();
	let phase = $state<"uploading" | "indexing">();

	const upload = createAction(async (file: File) => {
		const agent = auth.agent;
		if (!agent || !repoDid || !repo) return;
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
			const created = await uploadArtifact(agent, cobTarget(repo), didOf(repoDid), {
				file,
				oid
			});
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
		if (!agent || !repo) return;
		await deleteArtifact(
			agent,
			cobTarget(repo),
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
								? "Uploading to the knot"
								: "Waiting for the index"}
						</span>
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
		<ErrorAlert label={download.error} />

		{#if items.length > 0}
			<SettingsList padding="small">
				{#each items as artifact (artifact.uri)}
					<SettingsRow>
						{#snippet label()}
							<a
								data-testid="artifactDownload"
								href={downloadHref(artifact)}
								onclick={(event) => download.click(event, artifact)}
								download={artifact.name}
								title={artifact.name}
								class="group flex min-w-0 flex-1 items-center gap-xs self-stretch text-foreground-default no-underline hover:no-underline"
							>
								<Box
									class="size-3.5 shrink-0 text-foreground-muted"
									aria-hidden="true"
								/>
								<span class="min-w-0 truncate group-hover:underline"
									>{artifact.name}</span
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
							</a>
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
