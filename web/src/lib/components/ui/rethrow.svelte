<script module lang="ts">
	const raise = (error: unknown): never => {
		throw error;
	};

	export { rethrow };
</script>

{#snippet rethrow(error: unknown)}
	{raise(error)}
{/snippet}
