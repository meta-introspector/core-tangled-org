<script lang="ts">
	import { fromHex, pickerRGB, toHex } from "#lib/components/editor/pickerColor.ts";
	import Input from "#lib/components/ui/Input.svelte";

	let {
		hex,
		onpreview,
		recent,
		onclose
	}: {
		hex: string;
		onpreview: (hex: string) => void;
		recent: string[];
		onclose: () => void;
	} = $props();

	const id = $props.id();
	let color = $derived(fromHex(hex));
	let draft = $derived(hex);
	let selected = $derived(hex);
	const valid = $derived(/^#?(?:[\da-f]{3}|[\da-f]{6}|[\da-f]{8})$/i.test(draft));
	const clamp = (n: number) => Math.min(1, Math.max(0, n));

	function preview(value: string) {
		selected = value;
		onpreview(value);
	}

	function editHex(text: string) {
		draft = text;
		if (!valid) return;
		let value = text.startsWith("#") ? text : `#${text}`;
		if (color.alpha && value.length < 9) value = pickerRGB(value) + color.alpha;
		color = fromHex(value, color.hue);
		preview(value);
	}

	function useRecent(value: string) {
		draft = value;
		color = fromHex(value, color.hue);
		preview(value);
	}

	function adjust(next: Partial<typeof color>) {
		color = { ...color, ...next };
		draft = toHex(color);
		preview(draft);
	}

	function position(event: PointerEvent & { currentTarget: HTMLElement }) {
		const field = event.currentTarget;
		if (!event.isPrimary) return;
		if (event.type === "pointerdown") {
			if (event.button !== 0) return;
			field.setPointerCapture(event.pointerId);
		}
		if (!field.hasPointerCapture(event.pointerId)) return;
		const { left, top, width, height } = field.getBoundingClientRect();
		adjust({
			saturation: clamp((event.clientX - left) / width),
			value: clamp(1 - (event.clientY - top) / height)
		});
	}

	function nudge(event: KeyboardEvent) {
		const step = event.shiftKey ? 0.1 : 0.01;
		switch (event.key) {
			case "ArrowLeft":
				adjust({ saturation: clamp(color.saturation - step) });
				break;
			case "ArrowRight":
				adjust({ saturation: clamp(color.saturation + step) });
				break;
			case "ArrowUp":
				adjust({ value: clamp(color.value + step) });
				break;
			case "ArrowDown":
				adjust({ value: clamp(color.value - step) });
				break;
			case "Home":
				adjust({ saturation: 0 });
				break;
			case "End":
				adjust({ saturation: 1 });
				break;
			default:
				return;
		}
		event.preventDefault();
	}
</script>

<div class="flex flex-col gap-xs">
	<div
		class="field relative h-28 touch-none overflow-hidden rounded-md edge-ring-inset focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
		style:background-color={`hsl(${color.hue} 100% 50%)`}
		role="slider"
		tabindex="0"
		aria-label="Saturation and brightness"
		aria-valuemin={0}
		aria-valuemax={100}
		aria-valuenow={Math.round(color.saturation * 100)}
		aria-valuetext={`${Math.round(color.saturation * 100)}% saturation, ${Math.round(color.value * 100)}% brightness`}
		aria-describedby="{id}-keys"
		onpointerdown={position}
		onpointermove={position}
		onkeydown={nudge}
	>
		<span
			class="marker"
			style:left={`${color.saturation * 100}%`}
			style:top={`${(1 - color.value) * 100}%`}
		></span>
	</div>
	<span id="{id}-keys" class="sr-only"
		>Left and right adjust saturation. Up and down adjust brightness. Hold Shift for larger
		steps.</span
	>
	<div class="relative flex h-6 items-center">
		<input
			class="peer absolute inset-0 z-10 w-full cursor-pointer opacity-0"
			type="range"
			aria-label="Hue"
			min="0"
			max="360"
			value={color.hue}
			aria-valuetext={`${Math.round(color.hue)} degrees`}
			oninput={(event) => adjust({ hue: event.currentTarget.valueAsNumber })}
		/>
		<div
			class="hue relative mx-1.5 h-2.5 grow rounded-full edge-ring-inset peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-border-focus"
			aria-hidden="true"
		>
			<span class="marker top-1/2" style:left={`${color.hue / 3.6}%`}></span>
		</div>
	</div>
	<div class="flex items-center gap-xs">
		<span class="swatch size-8 shrink-0 overflow-hidden rounded-md" aria-hidden="true"
			><span
				class="block size-full rounded-[inherit] edge-ring-inset"
				style:background-color={selected}
			></span></span
		>
		<Input
			class="min-w-0 flex-1 font-mono"
			label="Hex color"
			error={!valid}
			value={draft}
			spellcheck={false}
			autocomplete="off"
			autocapitalize="off"
			placeholder="#rrggbb"
			oninput={(event) => editHex(event.currentTarget.value)}
			onblur={() => {
				if (valid) draft = selected;
			}}
			onkeydown={(event) => {
				if (event.key === "Enter") {
					event.preventDefault();
					if (valid) onclose();
				}
			}}
		/>
	</div>
	{#if recent.length}
		<div class="grid grid-cols-8 gap-2xs" role="group" aria-label="Recent colors">
			{#each recent as value (value)}
				<button
					type="button"
					class="swatch aspect-square w-full cursor-pointer rounded-sm focus-visible:outline-2 focus-visible:outline-border-focus"
					aria-label={`Use recent color ${value}`}
					title={value}
					onclick={() => useRecent(value)}
					><span
						class="block size-full rounded-[inherit] edge-ring-inset"
						style:background-color={value}
					></span></button
				>
			{/each}
		</div>
	{/if}
</div>

<style>
	.field {
		background-image:
			linear-gradient(to top, black, transparent),
			linear-gradient(to right, white, transparent);
		cursor: crosshair;
	}
	.marker {
		position: absolute;
		translate: -50% -50%;
		pointer-events: none;
		box-sizing: border-box;
		width: 0.875rem;
		height: 0.875rem;
		border: 2px solid white;
		border-radius: 50%;
		box-shadow:
			0 0 0 1px #0008,
			inset 0 0 0 1px #0004;
	}
	.hue {
		background: linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00);
	}
	.swatch {
		background: repeating-conic-gradient(
				var(--color-border-default) 0% 25%,
				var(--color-background-default) 0% 50%
			)
			0 0 / 0.65rem 0.65rem;
	}
</style>
