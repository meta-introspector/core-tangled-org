<script lang="ts">
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { STATUS_LABEL, type Status } from "#lib/status.ts";

	let status = $state<Status>("unknown");

	onMount(() => {
		const controller = new AbortController();
		fetch(resolve("/_internal/status"), { signal: controller.signal })
			.then((res) => (res.ok ? res.json() : { status: "unknown" }))
			.then((body: { status: Status }) => (status = body.status))
			.catch(() => {});
		return () => controller.abort();
	});
</script>

<span
	class="dot"
	data-status={status}
	role="img"
	aria-label={STATUS_LABEL[status]}
	title={STATUS_LABEL[status]}
></span>

<style>
	.dot {
		--dot: var(--color-foreground-placeholder);
		display: inline-block;
		flex: none;
		width: 0.5rem;
		height: 0.5rem;
		margin-inline-start: 0.4em;
		vertical-align: calc(0.5cap - 0.25rem + 1px);
		border-radius: 9999px;
		background: var(--dot);
	}
	.dot[data-status="up"] {
		--dot: var(--color-foreground-success);
	}
	.dot[data-status="degraded"],
	.dot[data-status="maintenance"] {
		--dot: var(--color-foreground-warning);
	}
	.dot[data-status="down"] {
		--dot: var(--color-foreground-danger);
	}
</style>
