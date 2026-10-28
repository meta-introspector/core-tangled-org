<script lang="ts">
	import RotateCcw from "$icon/rotate-ccw";
	import TriangleAlert from "$icon/triangle-alert";
	import Button from "#lib/components/ui/Button.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { resetFailureSoon } from "#lib/optimistic.svelte.ts";

	interface Props {
		retry: () => Promise<void>;
	}

	let { retry }: Props = $props();

	let retrying = $state(false);
	let failed = $state(false);
	resetFailureSoon(
		() => failed,
		() => (failed = false)
	);

	const run = async () => {
		retrying = true;
		try {
			await retry();
		} catch {
			failed = true;
		} finally {
			retrying = false;
		}
	};
</script>

<Tooltip content="Something went wrong. Try again." disabled={!failed}>
	<Button
		data-testid="retryPipeline"
		size="small"
		variant={failed ? "danger" : "ghost"}
		icon={failed ? TriangleAlert : RotateCcw}
		disabled={retrying}
		loading={retrying}
		onclick={run}
	>
		Retry
	</Button>
</Tooltip>
