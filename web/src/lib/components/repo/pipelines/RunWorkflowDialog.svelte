<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { untrack } from "svelte";
	import Play from "$icon/play";
	import Reload from "$icon/reload";
	import Cross from "$icon/cross";
	import { createAction } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { triggerManualPipeline } from "#lib/api/pipelineActions.ts";
	import type { BranchSummary } from "#lib/api/repo.ts";
	import { listWorkflowDefinitions, spindleReader } from "#lib/api/spindle.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import type * as CiDefs from "#lib/api/lexicons/types/org/tangled/ci/defs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import NoManualWorkflows from "#lib/components/repo/pipelines/NoManualWorkflows.svelte";
	import WorkflowInputs from "#lib/components/repo/pipelines/WorkflowInputs.svelte";
	import TargetBranchField from "#lib/components/repo/tickets/TargetBranchField.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Combobox from "#lib/components/ui/Combobox.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import {
		commitOf,
		definitionsError,
		inputError,
		inputKeyId,
		isManual,
		runError,
		shortSha,
		triggerInputs,
		type CustomInput
	} from "#lib/components/repo/pipelines/runWorkflow.ts";
	import type { Did } from "@atcute/lexicons";

	interface Props {
		open?: boolean;
		ownerHandle: string;
		repoName: string;
		repo: { repoDid?: string; knot?: string; private: boolean };
		spindle: string;
		loadBranches: () => Promise<BranchSummary[]>;
	}

	let {
		open = $bindable(false),
		ownerHandle,
		repoName,
		repo,
		spindle,
		loadBranches
	}: Props = $props();

	const auth = getAuth();
	const formId = $props.id();
	const workflowsId = `${formId}-workflows`;
	const inputsId = `${formId}-inputs`;

	let branch = $state("");
	let selected = $state<string[]>([]);
	let pickedByHand = false;
	let rows = $state<CustomInput[]>([]);
	let touchedWorkflows = $state(false);
	let attempted = $state(false);

	const branchList = createAction(
		() => loadBranches(),
		() => "Couldn't list this repository's branches"
	);

	const definitions = createAction(async (ref: string): Promise<CiDefs.Workflow[]> => {
		const reader = await spindleReader(spindle, repo, fetch);
		if (!reader) throw new Error("Couldn't reach this repository's spindle");
		const out = await listWorkflowDefinitions(reader, {
			repo: repo.repoDid as Did,
			ref
		});
		return out.workflows ?? [];
	});

	const workflows = $derived(definitions.data ?? []);
	const manual = $derived(workflows.filter(isManual));
	const commit = $derived(commitOf(workflows));
	const toRun = $derived(manual.filter((workflow) => selected.includes(workflow.id)));

	const submit = createAction(async () => {
		const agent = auth.agent;
		const target = spindleTargetOf(repo);
		if (!agent) throw new Error("Sign in to run workflows");
		if (!target || !commit) throw new Error("This repository has no DID on its spindle yet");
		const names = toRun.map((workflow) => workflow.id);
		const id = await triggerManualPipeline(agent, new URL(serviceUrlFor(spindle)), target, {
			commit,
			ref: `refs/heads/${branch}`,
			workflows: names,
			inputs: triggerInputs(rows)
		});
		open = false;
		await goto(
			resolve(
				`/${ownerHandle}/${repoName}/pipelines/${id}/workflow/${encodeURIComponent(names[0])}` as "/"
			)
		);
	});

	$effect(() => {
		if (open && untrack(() => !branchList.data && !branchList.loading)) void branchList.run();
	});

	$effect(() => {
		const list = branchList.data;
		if (!list || untrack(() => branch)) return;
		branch = (list.find((summary) => summary.isDefault) ?? list[0])?.name ?? "";
	});

	$effect(() => {
		if (open && branch) void definitions.run(branch);
	});

	$effect(() => {
		const ids = manual.map((workflow) => workflow.id);
		untrack(() => {
			const kept = selected.filter((id) => ids.includes(id));
			selected = pickedByHand && kept.length > 0 ? kept : ids;
		});
	});

	const summary = $derived(branchList.data?.find((candidate) => candidate.name === branch));
	const branchHint = $derived.by(() => {
		const sha = commit ?? summary?.hash;
		return sha ? `at ${shortSha(sha)}` : undefined;
	});

	const workflowOptions = $derived(
		manual.map((workflow) => ({
			value: workflow.id,
			hint:
				workflow.source.$type === "org.tangled.ci.defs#fileSource"
					? workflow.source.path
					: undefined
		}))
	);

	const workflowsError = $derived(
		manual.length > 0 && selected.length === 0 ? "Choose at least one workflow" : undefined
	);
	const shownWorkflowsError = $derived(
		attempted || touchedWorkflows ? workflowsError : undefined
	);

	const firstInvalid = $derived.by(() => {
		if (workflowsError) return workflowsId;
		const row = rows.find((candidate) => inputError(candidate, rows));
		return row ? inputKeyId(inputsId, row.id) : undefined;
	});

	const loadProblem = $derived(
		definitions.cause ? definitionsError(definitions.cause, branch) : undefined
	);
	const failure = $derived(submit.cause ? runError(submit.cause, branch) : undefined);
	const ready = $derived(
		!definitions.loading && !definitions.error && !!commit && manual.length > 0
	);
	const noManual = $derived(!!definitions.data && !definitions.loading && manual.length === 0);

	const run = () => {
		attempted = true;
		if (firstInvalid) {
			document.getElementById(firstInvalid)?.focus();
			return;
		}
		void submit.run();
	};
</script>

<Modal
	bind:open
	size="wide"
	title="Run workflow"
	description="Start a pipeline manually on a branch."
	testid="runWorkflowDialog"
>
	<form
		class="flex min-w-0 flex-col gap-lg pb-sm"
		novalidate
		onsubmit={(event) => {
			event.preventDefault();
			run();
		}}
	>
		{#if branchList.error}
			<ErrorAlert label={branchList.error}>
				{#snippet action()}
					<Button
						size="small"
						variant="ghost"
						icon={Reload}
						onclick={() => branchList.run()}>Retry</Button
					>
				{/snippet}
			</ErrorAlert>
		{:else}
			<TargetBranchField
				label="Branch"
				bind:value={branch}
				branches={(branchList.data ?? []).map((candidate) => candidate.name)}
				defaultBranch={branchList.data?.find((candidate) => candidate.isDefault)?.name ??
					""}
				disabled={!branchList.data || submit.loading}
				subtitle={branchHint}
			/>
		{/if}

		<Field label="Workflows" for={workflowsId} required>
			{#snippet children({ id })}
				<Combobox
					{id}
					multiple
					checkboxes
					matchTriggerWidth
					options={workflowOptions}
					bind:values={selected}
					onToggle={() => {
						pickedByHand = true;
						touchedWorkflows = true;
					}}
					loading={definitions.loading}
					disabled={definitions.loading || manual.length === 0 || submit.loading}
					error={!!shownWorkflowsError}
					placeholder={definitions.loading
						? "Loading eligible workflows…"
						: "Choose workflows"}
					searchPlaceholder="Find a workflow…"
					emptyLabel="No matching workflows"
				/>
				{#if shownWorkflowsError}
					<p class="typography-paragraph-small text-foreground-danger">
						{shownWorkflowsError}
					</p>
				{:else if ready}
					<p class="typography-paragraph-small text-foreground-muted">
						{toRun.length} of {manual.length} manual workflows selected
					</p>
				{/if}
			{/snippet}
		</Field>

		{#if loadProblem?.details}
			<ErrorAlert label={loadProblem.message}>
				{#snippet action()}
					<Button
						size="small"
						variant="ghost"
						icon={Reload}
						onclick={() => definitions.run(branch)}>Retry</Button
					>
				{/snippet}
				<p class="wrap-anywhere whitespace-pre-wrap">{loadProblem.details}</p>
			</ErrorAlert>
		{:else if loadProblem}
			<ErrorAlert label={loadProblem.message}>
				{#snippet action()}
					<Button
						size="small"
						variant="ghost"
						icon={Reload}
						onclick={() => definitions.run(branch)}>Retry</Button
					>
				{/snippet}
			</ErrorAlert>
		{:else if noManual}
			<NoManualWorkflows {branch} />
		{/if}

		{#if ready}
			<WorkflowInputs id={inputsId} bind:rows {attempted} disabled={submit.loading} />
		{/if}

		{#if failure?.details}
			<ErrorAlert label={failure.message}>
				<p class="wrap-anywhere whitespace-pre-wrap">{failure.details}</p>
			</ErrorAlert>
		{:else if failure?.stale}
			<ErrorAlert label={failure.message}>
				{#snippet action()}
					<Button
						size="small"
						variant="ghost"
						icon={Reload}
						onclick={() => definitions.run(branch)}>Retry</Button
					>
				{/snippet}
			</ErrorAlert>
		{:else if failure}
			<ErrorAlert label={failure.message} />
		{/if}

		<button type="submit" hidden aria-hidden="true" tabindex="-1"></button>
	</form>

	{#snippet footer()}
		<Button
			class="flex-1"
			icon={Cross}
			disabled={submit.loading}
			onclick={() => (open = false)}
		>
			Cancel
		</Button>
		<Button
			variant="primary"
			class="flex-1"
			icon={Play}
			loading={submit.loading}
			disabled={!ready}
			onclick={run}
		>
			Run {toRun.length > 1 ? `${toRun.length} workflows` : "workflow"}
		</Button>
	{/snippet}
</Modal>
