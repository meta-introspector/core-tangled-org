<script lang="ts">
	import Separator from "#lib/components/ui/Separator.svelte";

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

	const KEY_STEP = 10;

	const onkeydown = (event: KeyboardEvent) => {
		const grow = side === "before" ? 1 : -1;
		let next: number | undefined;
		if (event.key === "ArrowRight") next = width + grow * KEY_STEP;
		else if (event.key === "ArrowLeft") next = width - grow * KEY_STEP;
		else if (event.key === "Home") next = min;
		else if (event.key === "End") next = max;
		else if (event.key === "Enter") next = resetTo;
		if (next === undefined) return;
		event.preventDefault();
		width = clamp(next);
	};
</script>

<div
	role="separator"
	aria-orientation="vertical"
	aria-valuenow={width}
	aria-valuemin={min}
	aria-valuemax={max}
	aria-label={ariaLabel}
	tabindex="0"
	data-resizing={resizing || undefined}
	class="group hit-area-x-1 z-10 -mx-2xs flex w-2 shrink-0 cursor-ew-resize touch-none justify-center focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus {className}"
	onpointerdown={startResize}
	{onkeydown}
	ondblclick={() => {
		if (resetTo !== undefined) width = resetTo;
	}}
>
	<Separator orientation="vertical" class="group-hover:bg-border-strong" />
</div>
