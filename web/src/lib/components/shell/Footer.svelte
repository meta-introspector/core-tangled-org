<script lang="ts">
	import Halftone from "$lib/components/home/Halftone.svelte";
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import Logo from "$lib/components/ui/Logo.svelte";

	interface Props {
		variant?: "full" | "minimal";
	}

	interface FooterLink {
		label: string;
		href: string;
		internal?: true;
		newTab?: true;
		minimalLabel?: string;
		minimalOrder?: number;
	}

	interface FooterSection {
		title: string;
		links: FooterLink[];
	}

	let { variant = "full" }: Props = $props();

	const COPYRIGHT = "© 2026 Tangled Labs Oy.";

	const sections: FooterSection[] = [
		{
			title: "Resources",
			links: [
				{ label: "Blog", href: "https://blog.tangled.org", minimalOrder: 1 },
				{ label: "Docs", href: "https://docs.tangled.org", minimalOrder: 2 },
				{ label: "Source", href: "https://tangled.org/@tangled.org/core", minimalOrder: 3 },
				{ label: "Brand", href: "https://tangled.org/brand", minimalOrder: 4 }
			]
		},
		{
			title: "Social",
			links: [
				{
					label: "Discord",
					href: "https://chat.tangled.org",
					newTab: true,
					minimalOrder: 5
				},
				{ label: "IRC", href: "https://web.libera.chat/#tangled", newTab: true },
				{
					label: "Bluesky",
					href: "https://bsky.app/profile/tangled.org",
					newTab: true,
					minimalOrder: 6
				},
				{
					label: "X/Twitter",
					href: "https://x.com/tangled_org",
					newTab: true,
					minimalOrder: 7
				}
			]
		},
		{
			title: "Contact",
			links: [
				{ label: "team@tangled.org", href: "mailto:team@tangled.org" },
				{ label: "security@tangled.org", href: "mailto:security@tangled.org" }
			]
		},
		{
			title: "Legal",
			links: [
				{
					label: "Terms of service",
					minimalLabel: "Terms",
					href: "/terms",
					internal: true,
					minimalOrder: 8
				},
				{
					label: "Privacy policy",
					minimalLabel: "Privacy",
					href: "/privacy",
					internal: true,
					minimalOrder: 9
				}
			]
		}
	];

	const minimalLinks = sections
		.flatMap((section) => section.links)
		.filter((link) => link.minimalOrder !== undefined)
		.sort((a, b) => a.minimalOrder! - b.minimalOrder!);
</script>

{#snippet anchor(link: FooterLink, className: string, children: Snippet)}
	{#if link.internal}
		<a href={resolve(link.href as "/")} class={className}>{@render children()}</a>
	{:else}
		<a
			href={link.href}
			rel="external noopener noreferrer"
			target={link.newTab ? "_blank" : undefined}
			class={className}>{@render children()}</a
		>
	{/if}
{/snippet}

{#if variant === "minimal"}
	<footer
		class="mt-2xl w-full border-t border-border-default bg-background-default px-xl py-md pb-[calc(env(safe-area-inset-bottom)+1rem)]"
	>
		<div
			class="mx-auto flex max-w-page flex-wrap items-center justify-center gap-x-md gap-y-xs typography-paragraph-small text-foreground-muted"
		>
			<div
				class="order-last flex w-full items-center justify-center gap-x-xs sm:order-first sm:w-auto"
			>
				<a href={resolve("/")} class="flex items-center no-underline hover:no-underline">
					<img src="/logos/dolly.svg" alt="tangled" class="size-5 opacity-70" />
				</a>
				<span>{COPYRIGHT}</span>
			</div>
			{#each minimalLinks as link (link.href)}
				{#snippet label()}{link.minimalLabel ?? link.label}{/snippet}
				{@render anchor(
					link,
					"text-foreground-muted hover:text-foreground-default hover:underline",
					label
				)}
			{/each}
		</div>
	</footer>
{:else}
	<footer
		class="relative isolate z-10 px-sm pb-[calc(env(safe-area-inset-bottom)+0.75rem)] select-none md:px-xl md:pb-xl"
	>
		<Halftone fade="up" class="inset-x-0 -top-16 bottom-0 -z-10 md:-top-28" />
		<div
			class="mx-auto flex max-w-page flex-col gap-2xl rounded-2xl border border-border-default bg-background-default p-lg shadow-small md:p-2xl lg:flex-row lg:justify-between"
		>
			<div class="flex flex-col justify-between gap-md">
				<a
					href={resolve("/")}
					class="flex w-fit no-underline hover:no-underline"
					aria-label="Tangled home"
				>
					<Logo wordmark alpha class="h-6.5" />
				</a>
				<p class="typography-paragraph-small text-foreground-subtle">
					{COPYRIGHT} All rights reserved.
				</p>
			</div>

			<nav
				aria-label="Footer"
				class="grid grid-cols-2 gap-x-md gap-y-xl sm:grid-cols-4 sm:gap-x-2xl"
			>
				{#each sections as section (section.title)}
					<div class="flex min-w-0 flex-col gap-sm">
						<h2 class="typography-paragraph-regular font-bold text-foreground-default">
							{section.title}
						</h2>
						<ul class="flex flex-col gap-1">
							{#each section.links as link (link.href)}
								<li class="min-w-0">
									{#snippet label()}{link.label}{/snippet}
									{@render anchor(
										link,
										"typography-paragraph-regular hover:underline",
										label
									)}
								</li>
							{/each}
						</ul>
					</div>
				{/each}
			</nav>
		</div>
	</footer>
{/if}
