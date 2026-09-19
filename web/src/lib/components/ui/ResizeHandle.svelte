<script lang="ts">
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		width: number;
		min: number;
		max?: number;
		resetTo?: number;
		side: "before" | "after";
		resizing?: boolean;
		"aria-label"?: string;
		class?: string;
	}

	let {
		width = $bindable(),
		min,
		max,
		resetTo,
		side,
		resizing = $bindable(false),
		"aria-label": ariaLabel,
		class: className
	}: Props = $props();

	const clamp = (value: number) => Math.min(max ?? Infinity, Math.max(min, value));

	const startResize = (event: PointerEvent) => {
		const handle = event.currentTarget as HTMLElement;
		const startX = event.clientX;
		const startWidth = width;
		handle.setPointerCapture(event.pointerId);
		resizing = true;
		const move = (moved: PointerEvent) => {
			const delta = side === "before" ? moved.clientX - startX : startX - moved.clientX;
			width = clamp(startWidth + delta);
		};
		const stop = () => {
			resizing = false;
			handle.removeEventListener("pointermove", move);
			handle.removeEventListener("pointerup", stop);
			handle.removeEventListener("pointercancel", stop);
		};
		handle.addEventListener("pointermove", move);
		handle.addEventListener("pointerup", stop);
		handle.addEventListener("pointercancel", stop);
	};
</script>

<div
	role="separator"
	aria-orientation="vertical"
	aria-valuenow={width}
	aria-valuemin={min}
	aria-valuemax={max}
	aria-label={ariaLabel}
	data-resizing={resizing || undefined}
	class="group hit-area-x-1 z-10 -mx-2xs flex w-2 shrink-0 cursor-ew-resize touch-none justify-center transition-colors duration-150 {className}"
	onpointerdown={startResize}
	ondblclick={() => {
		if (resetTo !== undefined) width = resetTo;
	}}
>
	<Separator
		orientation="vertical"
		class="transition-colors duration-150 group-hover:bg-border-strong"
	/>
</div>
