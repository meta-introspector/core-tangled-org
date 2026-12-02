<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import { refreshAll } from "$app/navigation";
	import { orNull } from "#lib/api/load.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { importState, type ImportState } from "#lib/api/repo.ts";
	import { startImportPoll } from "#lib/components/repo/importPoll.ts";
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoRepoindexviewSkeletonFixture from "#lib/bones/repo-repoindexview--skeleton-fixture.bones.json";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import RepoPublicationRecovery from "#lib/components/settings/RepoPublicationRecovery.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { trackVisit } from "#lib/components/timeline/recents.svelte.ts";

	let { data } = $props();
	const auth = getAuth();

	trackVisit(async () => {
		const repo = await data.repo;
		return {
			kind: "repo",
			ownerHandle: repo.ownerHandle,
			ownerDid: repo.ownerDid,
			name: repo.name
		};
	});

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.content, data.repo]).then(([content, repo]) => ({
			repo,
			shas:
				content?.commits.status === "loaded"
					? content.commits.value.map((commit) => commit.hash)
					: []
		}))
	);

	let importStatus = $state<ImportState | null>(null);

	$effect(() => {
		const agent = auth.agent ?? undefined;
		const controller = new AbortController();
		let stopPoll: (() => void) | undefined;

		Promise.all([data.repo, Promise.resolve(data.importStatus)])
			.then(async ([repo, initialStatus]) => {
				if (controller.signal.aborted) return;
				const fetchState = () =>
					orNull(
						importState(repo, {
							agent,
							signal: controller.signal
						})
					);
				const status =
					repo.private && repo.importSource && agent ? await fetchState() : initialStatus;
				if (controller.signal.aborted) return;
				importStatus = status;
				const inFlight = status?.content === "fetching" || status?.content === "partial";
				if (!inFlight || !repo.repoDid) return;

				stopPoll = startImportPoll({
					fetchState,
					onState: (next) => {
						importStatus = next;
					},
					onSettled: () => void refreshAll()
				});
			})
			.catch(() => {});

		return () => {
			controller.abort();
			stopPoll?.();
		};
	});
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoindexviewSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{#if !repo.private && hasPrivateRepos(data)}
		<RepoPublicationRecovery
			ownerDid={repo.ownerDid}
			name={repo.rkey}
			bobbinUrl={data.publicConfig.bobbinUrl}
			delegationDid={data.publicConfig.delegationDid}
		/>
	{/if}
	<RepoIndexView
		{repo}
		{data}
		bobbinUrl={data.publicConfig.bobbinUrl}
		access={data.viewerAccess}
		{pipelineStatuses}
		{importStatus}
		retrySetup
		syncing={data.syncing}
	/>
</Pending>
