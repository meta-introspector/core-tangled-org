<script lang="ts">
	import { quartOut } from "svelte/easing";
	import { prefersReducedMotion } from "svelte/motion";
	import Plus from "$icon/plus";
	import { revealItem } from "#lib/motion/reveal.ts";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import WorkflowInputRow from "#lib/components/repo/pipelines/WorkflowInputRow.svelte";
	import {
		inputError,
		inputKeyId,
		type CustomInput
	} from "#lib/components/repo/pipelines/runWorkflow.ts";

	interface Props {
		id: string;
		rows: CustomInput[];
		attempted?: boolean;
		disabled?: boolean;
	}

	let { id, rows = $bindable(), attempted = false, disabled = false }: Props = $props();

	let touched = $state<Record<number, boolean>>({});

	const add = () => {
		const next = Math.max(-1, ...rows.map((row) => row.id)) + 1;
		rows.push({ id: next, key: "", value: "" });
		requestAnimationFrame(() => document.getElementById(inputKeyId(id, next))?.focus());
	};

	const remove = (gone: number) => {
		rows = rows.filter((row) => row.id !== gone);
	};

	const reveal = $derived({ duration: prefersReducedMotion.current ? 0 : 200, easing: quartOut });
</script>

<div class="flex flex-col gap-sm" role="group" aria-labelledby="{id}-label">
	<div class="flex items-end justify-between gap-md">
		<div class="flex min-w-0 flex-col gap-3xs">
			<p id="{id}-label">Inputs</p>
			<p class="typography-paragraph-small text-foreground-muted">
				Optional. Each input is available as
				<code class="typography-monospace-small">TANGLED_INPUT_&lt;NAME&gt;</code>.
			</p>
		</div>
		<Button class="shrink-0" icon={Plus} {disabled} onclick={add}>Add input</Button>
	</div>

	{#each rows as row (row.id)}
		<div class="min-w-0" in:revealItem={reveal}>
			<WorkflowInputRow
				id={inputKeyId(id, row.id)}
				bind:key={row.key}
				bind:value={row.value}
				error={attempted || touched[row.id] ? inputError(row, rows) : undefined}
				{disabled}
				onblur={() => (touched[row.id] = true)}
				onremove={() => remove(row.id)}
			/>
		</div>
	{:else}
		<SettingsEmpty message="No inputs yet" />
	{/each}
</div>
