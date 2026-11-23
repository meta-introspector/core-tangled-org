<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	/**
	 * The headlines' emboss, referenced from landing.css as `filter: url(#l-emboss)`. The
	 * text stays real HTML. The effect stack:
	 *   inner shadow  0 -1.63px, black 24%  → a dark lip along the glyph's lower edge
	 *   drop shadow   0  1.63px, black 50%  → a hard ledge, clipped outside the glyph
	 * Both colours come from the theme (--emboss-*), so light mode re-points them (the ink,
	 * 25% and 12%).
	 */
	interface Props {
		/** Shadow offset in px: 1.633 at 72px. */
		shadow?: number;
	}

	let { shadow = 1.72 }: Props = $props();
</script>

<svg class="emboss" aria-hidden="true" width="0" height="0">
	<defs>
		<filter id="l-emboss" color-interpolation-filters="sRGB">
			<!-- inner shadow: the glyph minus itself shifted up leaves its lower lip -->
			<feOffset in="SourceAlpha" dy={-shadow} result="innerShift" />
			<feComposite in="SourceAlpha" in2="innerShift" operator="out" result="innerMask" />
			<feFlood class="inner" />
			<feComposite in2="innerMask" operator="in" result="inner" />

			<!-- drop shadow, only outside the glyph (no shadow behind the glyph) -->
			<feOffset in="SourceAlpha" dy={shadow} result="dropShift" />
			<feComposite in="dropShift" in2="SourceAlpha" operator="out" result="dropMask" />
			<feFlood class="drop" />
			<feComposite in2="dropMask" operator="in" result="drop" />

			<feMerge>
				<feMergeNode in="drop" />
				<feMergeNode in="SourceGraphic" />
				<feMergeNode in="inner" />
			</feMerge>
		</filter>
	</defs>
</svg>

<style>
	.emboss {
		position: absolute;
	}
	.inner {
		flood-color: var(--emboss-inner-color);
		flood-opacity: var(--emboss-inner);
	}
	.drop {
		flood-color: var(--emboss-drop-color);
		flood-opacity: var(--emboss-drop);
	}
</style>
