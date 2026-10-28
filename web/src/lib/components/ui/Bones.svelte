<script module lang="ts">
	import { browser } from "$app/env";

	// each bone is [x%, y, w%, h, radius, container?, borderEdges?, hasBackground?]
	// json imports widen tuples to arrays, so the type stays loose
	type RawBone = (number | string | boolean)[];
	interface Shot {
		width: number;
		height: number;
		bones: RawBone[];
	}

	/** imported by the caller so each route only ships the geometry it renders */
	export interface BonesCapture {
		breakpoints: Record<string, Shot>;
	}

	// measuring would write state inside the boundary's suspension batch, which svelte rejects
	const viewport = () => (browser ? window.innerWidth : 1024);

	export const bonesShot = (capture: BonesCapture): Shot | null => {
		const widths = Object.keys(capture.breakpoints)
			.map(Number)
			.sort((a, b) => a - b);
		const match = widths.findLast((bp) => viewport() >= bp) ?? widths[0];
		return capture.breakpoints[String(match)] ?? null;
	};
</script>

<script lang="ts">
	import type { TransitionConfig } from "svelte/transition";
	import { CROSSFADE_DURATION, crossfadeEasing } from "#lib/motion/spring.ts";

	interface Props {
		capture: BonesCapture;
		class?: string;
		repeat?: number;
		/** keep a fixed-width region pinned to the right while the main region stays fluid */
		fixedRightWidth?: number;
		/** space occupied by handles/gaps between the fluid and fixed regions */
		fixedRightGap?: number;
	}

	let {
		capture,
		class: className,
		repeat = 1,
		fixedRightWidth,
		fixedRightGap = 0
	}: Props = $props();

	const width = viewport();
	const shot = $derived(bonesShot(capture));

	const exit = (node: HTMLElement): TransitionConfig => {
		const { width } = node.getBoundingClientRect();
		return {
			duration: CROSSFADE_DURATION,
			easing: crossfadeEasing,
			css: (t) =>
				`position: absolute; z-index: 1; width: ${width}px; pointer-events: none; opacity: ${t}`
		};
	};

	const isContainer = (bone: RawBone) => bone[5] === true;

	interface Layer {
		pulse: boolean;
		bones: RawBone[];
	}

	const layers = $derived.by(() => {
		if (!shot) return [];
		const captured = shot.width;
		const box = (bone: RawBone) => {
			const x = ((bone[0] as number) / 100) * captured;
			const y = bone[1] as number;
			return {
				left: x,
				top: y,
				right: x + ((bone[2] as number) / 100) * captured,
				bottom: y + (bone[3] as number)
			};
		};
		const result: Layer[] = [{ pulse: false, bones: [] }];
		const leaves: ReturnType<typeof box>[] = [];
		for (const bone of shot.bones) {
			const rect = box(bone);
			const tail = result[result.length - 1];
			if (!isContainer(bone)) {
				leaves.push(rect);
				if (tail.pulse) tail.bones.push(bone);
				else result.push({ pulse: true, bones: [bone] });
				continue;
			}
			if (bone[7] !== true && !bone[6]) continue;
			const covers = leaves.some(
				(leaf) =>
					leaf.left < rect.right &&
					rect.left < leaf.right &&
					leaf.top < rect.bottom &&
					rect.top < leaf.bottom
			);
			if (!covers) result[0].bones.push(bone);
			else if (tail.pulse) result.push({ pulse: false, bones: [bone] });
			else tail.bones.push(bone);
		}
		return result.filter((layer) => layer.bones.length > 0);
	});

	const horizontalStyle = (
		x: number,
		w: number,
		captured: number,
		circle: boolean,
		height: number
	): string[] => {
		const capturedX = (x / 100) * captured;
		const capturedWidth = (w / 100) * captured;
		const capturedMainWidth =
			fixedRightWidth === undefined ? 0 : captured - fixedRightWidth - fixedRightGap;
		const renderedMainWidth =
			fixedRightWidth === undefined ? 0 : width - fixedRightWidth - fixedRightGap;

		if (fixedRightWidth === undefined || capturedMainWidth <= 0 || renderedMainWidth <= 0) {
			return [`left:${x}%`, circle ? `width:${height}px` : `width:${w}%`];
		}

		if (capturedX >= capturedMainWidth) {
			const left = width - (captured - capturedX);
			return [`left:${left}px`, circle ? `width:${height}px` : `width:${capturedWidth}px`];
		}

		const scale = renderedMainWidth / capturedMainWidth;
		return [
			`left:${capturedX * scale}px`,
			circle ? `width:${height}px` : `width:${capturedWidth * scale}px`
		];
	};

	const boneStyle = (bone: RawBone, captured: number): string => {
		const x = bone[0] as number;
		const y = bone[1] as number;
		const w = bone[2] as number;
		const h = bone[3] as number;
		const radius = bone[4] as number | string;
		const edges = (bone[6] as number) ?? 0;
		const background = bone[7] === true;
		// stretching an avatar to percentage width turns it into an oval
		const circle = radius === "50%" && Math.abs((w / 100) * captured - h) < 4;
		const fill = isContainer(bone)
			? background
				? "var(--color-background-default)"
				: "transparent"
			: "var(--color-background-muted)";
		const border = (bit: number, side: string) =>
			edges & bit ? `border-${side}:1px solid var(--color-border-default);` : "";
		return [
			...horizontalStyle(x, w, captured, circle, h),
			`top:${y}px`,
			`height:${h}px`,
			`border-radius:${typeof radius === "string" ? radius : `${radius}px`}`,
			`background-color:${fill};`,
			border(1, "top"),
			border(2, "right"),
			border(4, "bottom"),
			border(8, "left")
		].join(";");
	};
</script>

{#if shot}
	<div class={className} aria-hidden="true" out:exit|global>
		{#each Array(repeat).keys() as index (index)}
			<div class="relative w-full" style="height:{shot.height}px">
				{#each layers as layer, l (l)}
					<div class="absolute inset-0 {layer.pulse ? 'bone-pulse' : ''}">
						{#each layer.bones as bone, i (i)}
							<div
								class="absolute box-border overflow-hidden"
								style={boneStyle(bone, shot.width)}
							></div>
						{/each}
					</div>
				{/each}
			</div>
		{/each}
	</div>
{/if}
