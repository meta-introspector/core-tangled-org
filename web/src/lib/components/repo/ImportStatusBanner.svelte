<script lang="ts">
	import { createBobbinClient } from "$lib/api/client";
	import { orNull } from "$lib/api/load";
	import { importState, type ImportState } from "$lib/api/repo";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TriangleAlert from "$icon/triangle-alert";

	interface Props {
		repo: RepoInfo;
		bobbinUrl: string;
		status: ImportState;
	}

	let { repo, bobbinUrl, status }: Props = $props();

	// parent await block recreates component on navigation
	let polled: ImportState | null = $state(null);
	const view = $derived(polled ?? status);
	const importing = $derived(view.content === "fetching" || view.content === "partial");

	$effect(() => {
		if (!importing || !repo.repoDid) return;
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
		const POLL_MIN_MS = 4_000;
		const POLL_MAX_MS = 60_000;
		let delay = POLL_MIN_MS;
		let timer: ReturnType<typeof setTimeout> | undefined;
		let cancelled = false;
		const recheck = async () => {
			const next = await orNull(importState(ctx, repo));
			if (cancelled) return;
			if (next) polled = next;
			if (!next || next.content === "failed") return;
			delay = Math.min(delay * 2, POLL_MAX_MS);
			timer = setTimeout(recheck, delay);
		};
		timer = setTimeout(recheck, delay);
		return () => {
			cancelled = true;
			if (timer) clearTimeout(timer);
		};
	});
</script>

{#if view.content === "failed"}
	<div
		class="flex items-start gap-2 rounded-sm bg-background-inset p-3 typography-paragraph-small text-foreground-danger"
		role="alert"
	>
		<TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
		<div class="flex flex-col gap-0.5">
			<p>The import from {view.source ?? "the source"} failed.</p>
			{#if view.reason}
				<p class="text-foreground-muted">{view.reason}</p>
			{/if}
		</div>
	</div>
{:else}
	<div
		class="flex items-center gap-2 rounded-sm bg-background-inset p-3 typography-paragraph-small"
		role="status"
	>
		<Spinner class="size-4 shrink-0" />
		<p>
			This repository is still importing from {view.source ?? "its source"}. It will fill in
			here as the import progresses.
		</p>
	</div>
{/if}
