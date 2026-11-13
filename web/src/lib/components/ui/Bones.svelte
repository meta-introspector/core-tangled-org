<script module lang="ts">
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

	const shimmerMsPerBand = (2.5 / Math.cos((20 * Math.PI) / 180)) * 1.75;

	function shimmer(node: HTMLElement) {
		const band = Math.min(Math.max(document.documentElement.clientWidth * 0.4, 80), 320);
		node.style.setProperty(
			"--bone-shimmer-duration",
			`${Math.round(band * shimmerMsPerBand)}ms`
		);
		for (const animation of node.getAnimations({ subtree: true })) {
			if (animation instanceof CSSAnimation && animation.animationName === "bone-shimmer") {
				animation.startTime = 0;
			}
		}
	}
</script>

<script lang="ts">
	import { browser } from "$app/env";
	import { skeletonExit, trackSkeleton } from "#lib/components/ui/skeletonExit.ts";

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

	// measuring would write state inside the boundary's suspension batch, which svelte rejects
	const width = browser ? window.innerWidth : 1024;
	const shot = $derived.by(() => {
		const widths = Object.keys(capture.breakpoints)
			.map(Number)
			.sort((a, b) => a - b);
		const match = widths.findLast((bp) => width >= bp) ?? widths[0];
		return capture.breakpoints[String(match)] ?? null;
	});

	const isContainer = (bone: RawBone) => bone[5] === true;

	interface Layer {
		leaf: boolean;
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
		const result: Layer[] = [{ leaf: false, bones: [] }];
		const leaves: ReturnType<typeof box>[] = [];
		for (const bone of shot.bones) {
			const rect = box(bone);
			const tail = result[result.length - 1];
			if (!isContainer(bone)) {
				leaves.push(rect);
				if (tail.leaf) tail.bones.push(bone);
				else result.push({ leaf: true, bones: [bone] });
				continue;
			}
			if (!bone[7] && !bone[6]) continue;
			const covers = leaves.some(
				(leaf) =>
					leaf.left < rect.right &&
					rect.left < leaf.right &&
					leaf.top < rect.bottom &&
					rect.top < leaf.bottom
			);
			if (!covers) result[0].bones.push(bone);
			else if (tail.leaf) result.push({ leaf: false, bones: [bone] });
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
		const surface = bone[7];
		// stretching an avatar to percentage width turns it into an oval
		const circle = radius === "50%" && Math.abs((w / 100) * captured - h) < 4;
		const fill = !isContainer(bone)
			? "var(--color-background-muted)"
			: typeof surface === "string"
				? `var(--color-background-${surface})`
				: surface === true
					? "var(--color-background-default)"
					: "transparent";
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
	<div
		class={["bone-enter", className]}
		aria-hidden="true"
		data-skeleton
		{@attach shimmer}
		{@attach trackSkeleton}
		out:skeletonExit|global
	>
		{#each Array(repeat).keys() as index (index)}
			<div class="relative w-full" style="height:{shot.height}px">
				{#each layers as layer, l (l)}
					<div class="absolute inset-0">
						{#each layer.bones as bone, i (i)}
							<div
								class={[
									"absolute box-border overflow-hidden",
									layer.leaf && "bone-shimmer"
								]}
								style={boneStyle(bone, shot.width)}
							></div>
						{/each}
					</div>
				{/each}
			</div>
		{/each}
	</div>
{/if}
