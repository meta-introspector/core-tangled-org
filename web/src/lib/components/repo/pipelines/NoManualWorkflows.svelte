<script lang="ts">
	interface Props {
		branch: string;
	}

	let { branch }: Props = $props();
</script>

<div class="flex flex-col gap-xs rounded-md bg-background-inset p-sm typography-paragraph-small">
	<p>
		No workflow on <span class="font-medium wrap-anywhere">{branch}</span> can be triggered manually.
	</p>
	<p class="text-foreground-muted">
		Add a manual trigger to a workflow under <code class="typography-monospace-small"
			>.tangled/workflows</code
		>:
	</p>
	<pre class="typography-monospace-small">when:
  - event: manual</pre>
</div>
