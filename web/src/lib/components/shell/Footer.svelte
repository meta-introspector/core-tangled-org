<script lang="ts">
	import { resolve } from '$app/paths';
	import LogotypeSmall from '../ui/LogotypeSmall.svelte';
	import FileText from '$icon/file-text';
	import Shield from '$icon/shield';
	import BookOpen from '$icon/book-open';
	import Book from '$icon/book';
	import Code from '$icon/code';
	import Paintbrush from '$icon/paintbrush';
	import MessageCircle from '$icon/message-circle';
	import Hash from '$icon/hash';
	import Mail from '$icon/mail';
	import ShieldCheck from '$icon/shield-check';

	interface Props {
		variant?: 'full' | 'minimal';
	}

	type FooterIcon =
		| 'terms'
		| 'privacy'
		| 'blog'
		| 'docs'
		| 'source'
		| 'brand'
		| 'discord'
		| 'irc'
		| 'bluesky'
		| 'twitter'
		| 'email'
		| 'security';
	type FooterLayout = 'desktop' | 'mobile' | 'minimal';

	interface FooterLinkAttributes {
		target?: '_blank';
	}

	interface FooterLink {
		label: string;
		href: string;
		icon: FooterIcon;
		internal?: true;
		minimalLabel?: string;
		minimalOrder?: number;
		attributes?: FooterLinkAttributes;
		desktopAttributes?: FooterLinkAttributes;
	}

	interface FooterSection {
		title: string;
		links: FooterLink[];
	}

	let { variant = 'full' }: Props = $props();

	const appPath = (path: string) => resolve(path as '/');
	const headerStyle = 'text-fg font-bold text-sm tracking-wide mb-1';
	const mobileHeaderStyle = 'text-fg font-bold text-xs tracking-wide mb-1';
	const linkStyle = 'inline-flex items-center gap-1 text-fg-subtle hover:text-fg hover:underline';
	const minimalLinkStyle = 'text-fg-subtle hover:text-fg hover:underline';
	const externalLinkAttributes = { target: '_blank' } as const;

	const footerSections: FooterSection[] = [
		{
			title: 'Legal',
			links: [
				{
					label: 'Terms of service',
					minimalLabel: 'Terms',
					href: '/terms',
					internal: true,
					icon: 'terms',
					minimalOrder: 8
				},
				{
					label: 'Privacy policy',
					minimalLabel: 'Privacy',
					href: '/privacy',
					internal: true,
					icon: 'privacy',
					minimalOrder: 9
				}
			]
		},
		{
			title: 'Resources',
			links: [
				{
					label: 'Blog',
					href: 'https://blog.tangled.org',
					icon: 'blog',
					minimalOrder: 1,
					desktopAttributes: externalLinkAttributes
				},
				{
					label: 'Docs',
					href: 'https://docs.tangled.org',
					icon: 'docs',
					minimalOrder: 2
				},
				{
					label: 'Source',
					href: 'https://tangled.org/@tangled.org/core',
					icon: 'source',
					minimalOrder: 3
				},
				{
					label: 'Brand',
					href: 'https://tangled.org/brand',
					icon: 'brand',
					minimalOrder: 4
				}
			]
		},
		{
			title: 'Social',
			links: [
				{
					label: 'Discord',
					href: 'https://chat.tangled.org',
					icon: 'discord',
					minimalOrder: 5,
					attributes: externalLinkAttributes
				},
				{
					label: 'IRC',
					href: 'https://web.libera.chat/#tangled',
					icon: 'irc',
					attributes: externalLinkAttributes
				},
				{
					label: 'Bluesky',
					href: 'https://bsky.app/profile/tangled.org',
					icon: 'bluesky',
					minimalOrder: 6,
					attributes: externalLinkAttributes
				},
				{
					label: 'Twitter (X)',
					href: 'https://x.com/tangled_org',
					icon: 'twitter',
					minimalOrder: 7,
					attributes: externalLinkAttributes
				}
			]
		},
		{
			title: 'Contact',
			links: [
				{
					label: 'team@tangled.org',
					href: 'mailto:team@tangled.org',
					icon: 'email'
				},
				{
					label: 'security@tangled.org',
					href: 'mailto:security@tangled.org',
					icon: 'security'
				}
			]
		}
	];

	const minimalFooterLinks = footerSections
		.flatMap((section) => section.links)
		.filter((link) => typeof link.minimalOrder === 'number')
		.sort((a, b) => (a.minimalOrder ?? 0) - (b.minimalOrder ?? 0));

	const linkAttributes = (link: FooterLink, layout: FooterLayout) =>
		layout === 'desktop' ? (link.desktopAttributes ?? link.attributes) : link.attributes;
	const linkTarget = (link: FooterLink, layout: FooterLayout) =>
		linkAttributes(link, layout)?.target;
</script>

{#snippet footerIcon(icon: FooterIcon)}
	{#if icon === 'terms'}
		<FileText class="size-4 shrink-0" />
	{:else if icon === 'privacy'}
		<Shield class="size-4 shrink-0" />
	{:else if icon === 'blog'}
		<BookOpen class="size-4 shrink-0" />
	{:else if icon === 'docs'}
		<Book class="size-4 shrink-0" />
	{:else if icon === 'source'}
		<Code class="size-4 shrink-0" />
	{:else if icon === 'brand'}
		<Paintbrush class="size-4 shrink-0" />
	{:else if icon === 'discord'}
		<MessageCircle class="size-4 shrink-0" />
	{:else if icon === 'irc'}
		<Hash class="size-4 shrink-0" />
	{:else if icon === 'bluesky'}
		<svg class="size-4 shrink-0" viewBox="-3 -3 30 30" fill="none" stroke="currentColor" stroke-width="2.25">
			<path d="M12 10.8c-1.087-2.114-4.046-6.053-6.798-7.995C2.566.944 1.561 1.266.902 1.565.139 1.908 0 3.08 0 3.768c0 .69.378 5.65.624 6.479.815 2.736 3.713 3.66 6.383 3.364.136-.02.275-.039.415-.056-.138.022-.276.04-.415.056-3.912.58-7.387 2.005-2.83 7.078 5.013 5.19 6.87-1.113 7.823-4.308.953 3.195 2.05 9.271 7.733 4.308 4.267-4.308 1.172-6.498-2.74-7.078a8.741 8.741 0 0 1-.415-.056c.14.017.279.036.415.056 2.67.297 5.568-.628 6.383-3.364.246-.828.624-5.79.624-6.478 0-.69-.139-1.861-.902-2.206-.659-.298-1.664-.62-4.3 1.24C16.046 4.748 13.087 8.687 12 10.8Z" />
		</svg>
	{:else if icon === 'twitter'}
		<svg class="size-4 shrink-0" viewBox="0 0 24 24" fill="currentColor">
			<path
				d="M18.244 2.25h3.308l-7.227 8.26 8.502 11.24H16.17l-5.214-6.817L4.99 21.75H1.68l7.73-8.835L1.254 2.25H8.08l4.713 6.231zm-1.161 17.52h1.833L7.084 4.126H5.117z"
			/>
		</svg>
	{:else if icon === 'email'}
		<Mail class="size-4 shrink-0" />
	{:else if icon === 'security'}
		<ShieldCheck class="size-4 shrink-0" />
	{/if}
{/snippet}

{#if variant === 'minimal'}
	<footer
		class="w-full border-t border-border-subtle bg-surface px-6 py-4 pb-[calc(env(safe-area-inset-bottom)+1rem)]"
	>
		<div
			class="mx-auto flex max-w-screen-lg flex-wrap items-center justify-center gap-x-4 gap-y-2 text-sm text-fg-subtle"
		>
			<div
				class="order-last flex w-full items-center justify-center gap-x-2 sm:order-first sm:w-auto"
			>
				<a href={resolve('/')} class="flex items-center no-underline hover:no-underline">
					<img src="/logos/dolly.svg" alt="tangled" class="size-5 opacity-70" />
				</a>
				<span>&copy; 2026 Tangled Labs Oy.</span>
			</div>
			{#each minimalFooterLinks as link (link.href)}
				{#if link.internal}
					<a href={appPath(link.href)} class={minimalLinkStyle}>{link.minimalLabel ?? link.label}</a
					>
				{:else}
					<a
						href={link.href}
						class={minimalLinkStyle}
						target={linkTarget(link, 'minimal')}
						rel="external noopener noreferrer">{link.minimalLabel ?? link.label}</a
					>
				{/if}
			{/each}
		</div>
	</footer>
{:else}
	<footer class="z-10 pb-[env(safe-area-inset-bottom)] select-none">
		<div class="w-full bg-surface p-8">
			<div class="mx-auto px-4">
				<div class="flex flex-col gap-8 text-fg-subtle">
					<div
						class="hidden lg:grid lg:grid-cols-[1fr_minmax(0,1024px)_1fr] lg:items-start lg:gap-8"
					>
						<div>
							<a href={resolve('/')} class="flex gap-2 no-underline hover:no-underline">
								<LogotypeSmall />
							</a>
						</div>

						<div class="grid grid-cols-4 gap-2">
							{#each footerSections as section (section.title)}
								<div class="flex flex-col gap-1">
									<div class={headerStyle}>{section.title}</div>
									{#each section.links as link (link.href)}
										{#if link.internal}
											<a href={appPath(link.href)} class={linkStyle}>
												{@render footerIcon(link.icon)}
												<span>{link.label}</span>
											</a>
										{:else}
											<a
												href={link.href}
												class={linkStyle}
												target={linkTarget(link, 'desktop')}
												rel="external noopener noreferrer"
											>
												{@render footerIcon(link.icon)}
												<span>{link.label}</span>
											</a>
										{/if}
									{/each}
								</div>
							{/each}
						</div>

						<div class="text-right">
							<div class="text-xs">&copy; 2026 Tangled Labs Oy. All rights reserved.</div>
						</div>
					</div>

					<div class="flex flex-col gap-8 lg:hidden">
						<div class="mb-4 md:mb-0">
							<a href={resolve('/')} class="flex gap-2 no-underline hover:no-underline">
								<LogotypeSmall />
							</a>
						</div>

						<div class="grid grid-cols-1 gap-6 sm:grid-cols-1 md:grid-cols-4 md:gap-2">
							{#each footerSections as section (section.title)}
								<div class="flex flex-col gap-1">
									<div class={mobileHeaderStyle}>{section.title}</div>
									{#each section.links as link (link.href)}
										{#if link.internal}
											<a href={appPath(link.href)} class={linkStyle}>
												{@render footerIcon(link.icon)}
												<span>{link.label}</span>
											</a>
										{:else}
											<a
												href={link.href}
												class={linkStyle}
												target={linkTarget(link, 'mobile')}
												rel="external noopener noreferrer"
											>
												{@render footerIcon(link.icon)}
												<span>{link.label}</span>
											</a>
										{/if}
									{/each}
								</div>
							{/each}
						</div>

						<div class="text-center">
							<div class="text-xs">&copy; 2026 Tangled Labs Oy. All rights reserved.</div>
						</div>
					</div>
				</div>
			</div>
		</div>
	</footer>
{/if}
