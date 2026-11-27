<script lang="ts">
	import RotateCcw from "$icon/rotate-ccw";
	import TriangleAlert from "$icon/triangle-alert";
	import Button from "#lib/components/ui/Button.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { ClientResponseError } from "#lib/api/client.ts";
	import { repoAccessErrorMessage } from "#lib/api/load.ts";
	import { resetFailureSoon } from "#lib/optimistic.svelte.ts";

	interface Props {
		retry: () => Promise<void>;
	}

	let { retry }: Props = $props();

	let retrying = $state(false);
	let failure = $state<string>();
	resetFailureSoon(
		() => failure !== undefined,
		() => (failure = undefined)
	);

	const run = async () => {
		retrying = true;
		try {
			await retry();
		} catch (cause) {
			failure =
				repoAccessErrorMessage(cause) ??
				(cause instanceof ClientResponseError && cause.status === 404
					? "Pipeline not found."
					: "Something went wrong. Try again.");
		} finally {
			retrying = false;
		}
	};
</script>

<Tooltip content={failure ?? ""} disabled={!failure}>
	<Button
		data-testid="retryPipeline"
		size="small"
		variant={failure ? "danger" : "ghost"}
		icon={failure ? TriangleAlert : RotateCcw}
		disabled={retrying}
		loading={retrying}
		onclick={run}
	>
		Retry
	</Button>
</Tooltip>
