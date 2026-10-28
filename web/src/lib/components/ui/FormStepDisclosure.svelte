<script lang="ts">
	import type { Snippet } from "svelte";
	import Minus from "$icon/minus";
	import Plus from "$icon/plus";
	import { formStep, type FormStepVariants } from "#lib/components/ui/FormStep.svelte";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";

	interface Props {
		title: string;
		connected?: FormStepVariants["connected"];
		last?: FormStepVariants["last"];
		class?: string;
		children: Snippet;
	}

	let { title, connected, last, class: className, children }: Props = $props();

	const slot = $derived(formStep({ connected, last, spacing: "none", markerAlign: "middle" }));
</script>

<details class={["group/step", className]}>
	<summary
		class={slot.root({
			class: "cursor-pointer list-none items-center group-open/step:[border-image:none]"
		})}
	>
		<StepMarker class={slot.marker()}>
			<Plus class="size-4 group-open/step:hidden" aria-hidden="true" />
			<Minus class="hidden size-4 group-open/step:block" aria-hidden="true" />
		</StepMarker>
		<div class={slot.body()}>
			<h2 class={slot.title()}>{title}</h2>
		</div>
	</summary>
	<div class={slot.root()}>
		<div class={slot.body({ class: "pt-md" })}>
			{@render children()}
		</div>
	</div>
</details>
