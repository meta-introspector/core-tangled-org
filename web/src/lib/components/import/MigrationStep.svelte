<script module lang="ts">
	export interface MigrationItem {
		id: string | number;
		name: string;
		migration: {
			status: "idle" | "submitting" | "error" | "success";
			error?: string;
			task?: { taskId: string; name: string };
			jobId?: string;
			jobStatus?: string;
			jobError?: string;
			repoDid?: string;
		};
	}
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import CircleUserRound from "$icon/circle-user-round";
	import RotateCcw from "$icon/rotate-ccw";
	import UserKey from "$icon/user-key";
	import { grantRefused, migrationRunning } from "$lib/api/migrator";
	import Button from "$lib/components/ui/Button.svelte";
	import MigrationRow, { stageLabel } from "./MigrationRow.svelte";
	import StartedBanner from "./StartedBanner.svelte";
	import Step from "./Step.svelte";

	interface Props {
		number: number;
		title?: string;
		disabled?: boolean;
		items: MigrationItem[];
		running?: boolean;
		failed?: boolean;
		userHandle?: string;
		bannerNote?: string;
		id?: string;
		onRetry?: (item: MigrationItem) => void;
		// set while a job needs a new grant, which puts an authorize button in the footer
		onAuthorize?: () => void;
	}

	let {
		number,
		title = "Migration",
		disabled = false,
		items,
		running,
		failed,
		userHandle,
		bannerNote,
		id,
		onRetry,
		onAuthorize
	}: Props = $props();

	let bannerVisible = $state(true);

	const isRunning = $derived(
		running ??
			items.some((item) => {
				const m = item.migration;
				return (
					m.status === "submitting" ||
					(m.status === "success" &&
						m.jobStatus !== undefined &&
						migrationRunning(m.jobStatus))
				);
			})
	);

	const isFailed = $derived(
		failed ??
			items.some((item) => {
				const m = item.migration;
				return (
					m.status === "error" || (m.status === "success" && m.jobStatus !== "completed")
				);
			})
	);
</script>

<Step {number} {title} disabled={disabled && items.length === 0} {id}>
	{#if !items.length}
		<p class="typography-paragraph-small text-foreground-muted">No migrations started yet.</p>
	{:else}
		{#if bannerVisible}
			<div class="mb-3">
				<StartedBanner onDismiss={() => (bannerVisible = false)} note={bannerNote} />
			</div>
		{/if}
		<div class="flex flex-col gap-2" aria-live="polite">
			{#each items as item (item.id)}
				{@const m = item.migration}
				{@const itemFailed =
					m.status === "error" ||
					(m.status === "success" &&
						(m.jobStatus === "failed" || m.jobStatus === "authorization_required"))}
				{@const state = itemFailed
					? "failed"
					: m.status === "success" && m.jobStatus === "completed"
						? "done"
						: "running"}
				<div>
					<MigrationRow
						label={item.name}
						{state}
						percent={state === "done" ? 100 : undefined}
						stage={state === "running" && m.status === "success" && m.jobStatus
							? stageLabel(m.jobStatus)
							: undefined}
						href={userHandle &&
						m.status === "success" &&
						m.jobStatus === "completed" &&
						m.task
							? resolve(`/${userHandle}/${m.task.name}` as "/")
							: undefined}
					/>
					{#if itemFailed}
						<div class="mt-1 flex items-start justify-between gap-2 px-1">
							<p class="typography-paragraph-small break-all text-foreground-danger">
								{m.status === "error"
									? m.error
									: grantRefused(m.jobStatus, m.jobError)
										? "The migrator lost access to your account or to the source. Authorize it again, then retry."
										: (m.jobError ?? "The migration failed")}
							</p>
							{#if onRetry}
								<Button
									size="small"
									icon={RotateCcw}
									disabled={isRunning}
									onclick={() => onRetry(item)}
								>
									Retry
								</Button>
							{/if}
						</div>
					{/if}
				</div>
			{/each}
		</div>
		{#if !isRunning}
			<div class="mt-4 flex justify-end gap-2">
				{#if onAuthorize}
					<Button variant="primary" icon={UserKey} onclick={onAuthorize}>
						Authorize the migrator
					</Button>
				{/if}
				<Button
					href={userHandle
						? (resolve(`/${userHandle}?tab=repos` as "/") as `/${string}`)
						: undefined}
					variant={isFailed ? "default" : "primary"}
					icon={CircleUserRound}
				>
					All my repositories<ArrowRight class="size-4" aria-hidden="true" />
				</Button>
			</div>
		{/if}
	{/if}
</Step>
