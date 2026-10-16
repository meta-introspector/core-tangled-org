<script lang="ts">
	import { MediaQuery } from "svelte/reactivity";
	import Copy from "$icon/copy";
	import type { SiteLink } from "#lib/components/landing/shell/links.ts";

	/*
	 * A link that copies instead (the footer's Contact). With a mouse, hover
	 * or focus shows a chip under it — "Copy email address" — and a click copies `text` and
	 * says so. On touch there's no hover to explain the copy, so it stays a plain link
	 * (mailto:). If the clipboard is refused, the click goes through to the link too.
	 */

	let { link, text }: { link: SiteLink; text: string } = $props();

	const mouse = new MediaQuery("(hover: hover) and (pointer: fine)", false);
	const id = $props.id();

	let copied = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function onclick(event: MouseEvent) {
		if (!mouse.current || !navigator.clipboard) return;
		event.preventDefault();
		try {
			await navigator.clipboard.writeText(text);
		} catch {
			location.href = link.href;
			return;
		}
		copied = true;
		clearTimeout(timer);
		timer = setTimeout(() => (copied = false), 1800);
	}

	$effect(() => () => clearTimeout(timer));
</script>

<span class="cl" class:copied>
	<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- a mailto: link -->
	<a href={link.href} {onclick} aria-describedby={mouse.current ? id : undefined}>{link.label}</a>
	<span class="cl-tip" {id} role="tooltip">
		<Copy aria-hidden="true" />
		<span>{copied ? "Email address copied" : "Copy email address"}</span>
	</span>
	<span class="l-sr" aria-live="polite">{copied ? "Email address copied" : ""}</span>
</span>

<style>
	.cl {
		position: relative;
		display: inline-block;
	}

	/* The chip: the surface in a hairline, small, a little under the link. Only where
	   there's a mouse to hover with. */
	.cl-tip {
		position: absolute;
		top: calc(100% + 12px);
		left: 50%;
		z-index: 5;
		display: none;
		align-items: center;
		gap: 4px;
		padding: 8px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--color-background-default);
		box-shadow: var(--pill-shadow);
		color: var(--muted);
		font-size: var(--text-small);
		font-weight: 450;
		line-height: 1.4;
		letter-spacing: -0.01em;
		white-space: nowrap;
		pointer-events: none;
		opacity: 0;
		translate: -50% -4px;
		transition:
			opacity 0.15s ease,
			translate 0.2s var(--ease-out);
	}
	.cl-tip span {
		text-box: trim-both cap alphabetic;
	}
	.cl-tip :global(svg) {
		width: 14px;
		height: 14px;
	}
	@media (hover: hover) and (pointer: fine) {
		.cl-tip {
			display: flex;
		}
		.cl:hover .cl-tip,
		.cl:has(a:focus-visible) .cl-tip,
		.cl.copied .cl-tip {
			opacity: 1;
			translate: -50% 0;
		}
	}
	.cl.copied .cl-tip {
		color: var(--text);
	}
</style>
