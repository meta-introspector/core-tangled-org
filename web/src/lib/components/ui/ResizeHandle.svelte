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
		"aria-controls"?: string;
		class?: string;
	}

	let {
		width = $bindable(),
		min,
		max,
		resetTo,
		side,
		resizing = $bindable(false),
		"aria-label": ariaLabel = "Resize panels",
		"aria-controls": controls,
		class: className
	}: Props = $props();

	const clamp = (value: number) => Math.min(max ?? Infinity, Math.max(min, value));
	const growth = (handle: HTMLElement) =>
		(side === "before" ? 1 : -1) * (getComputedStyle(handle).direction === "rtl" ? -1 : 1);
	const reset = () => {
		if (resetTo !== undefined) width = clamp(resetTo);
	};

	const startResize = (event: PointerEvent) => {
		if (event.button !== 0) return;
		const handle = event.currentTarget as HTMLElement;
		const startX = event.clientX;
		const startWidth = width;
		const direction = growth(handle);
		handle.setPointerCapture(event.pointerId);
		resizing = true;
		const move = (moved: PointerEvent) => {
			width = clamp(startWidth + (moved.clientX - startX) * direction);
		};
		const stop = () => {
			resizing = false;
			handle.removeEventListener("pointermove", move);
			handle.removeEventListener("pointerup", stop);
			handle.removeEventListener("pointercancel", stop);
			handle.removeEventListener("lostpointercapture", stop);
		};
		handle.addEventListener("pointermove", move);
		handle.addEventListener("pointerup", stop);
		handle.addEventListener("pointercancel", stop);
		handle.addEventListener("lostpointercapture", stop);
	};

	function onkeydown(event: KeyboardEvent & { currentTarget: HTMLDivElement }) {
		switch (event.key) {
			case "ArrowLeft":
			case "ArrowRight": {
				const delta = event.key === "ArrowLeft" ? -16 : 16;
				width = clamp(width + delta * growth(event.currentTarget));
				break;
			}
			case "Home":
				width = min;
				break;
			case "End":
				if (max === undefined) return;
				width = max;
				break;
			case "Enter":
				if (resetTo === undefined) return;
				reset();
				break;
			default:
				return;
		}
		event.preventDefault();
	}
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (A focusable separator is the ARIA window splitter pattern.) -->
<div
	role="separator"
	aria-orientation="vertical"
	aria-valuenow={width}
	aria-valuemin={min}
	aria-valuemax={max}
	aria-label={ariaLabel}
	aria-controls={controls}
	tabindex="0"
	data-resizing={resizing || undefined}
	class="group hit-area-x-1 z-10 -mx-2xs flex w-2 shrink-0 cursor-ew-resize touch-none justify-center rounded-sm focus-visible:outline-2 focus-visible:outline-border-focus {className}"
	onpointerdown={startResize}
	ondblclick={reset}
	{onkeydown}
>
	<Separator
		orientation="vertical"
		class="group-hover:bg-border-strong group-focus-visible:bg-border-focus group-data-resizing:bg-border-strong"
	/>
</div>
