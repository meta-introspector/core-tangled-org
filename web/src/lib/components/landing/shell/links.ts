// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

/*
 * The landing page's links: the navbar, the mobile menu and the footer. Internal paths are
 * resolved where they're rendered. Pages that don't exist yet (Changelog,
 * Roadmap) point at what's closest until they do.
 */

export interface SiteLink {
	label: string;
	href: string;
	/** Leaves the site: opens in a new tab. */
	external?: boolean;
	/** Copied to the clipboard on click where there's a mouse (CopyLink); touch follows href. */
	copy?: string;
	reload?: boolean;
	status?: boolean;
}

const BLOG = "https://tangled.org/blog";
const DOCS = "https://tangled.org/docs";
const CONTACT = "team@tangled.org";

export const NAV: SiteLink[] = [
	{ label: "Explore", href: "/timeline" },
	{ label: "Blog", href: "/blog", reload: true },
	{ label: "Docs", href: "/docs", reload: true },
	{ label: "About", href: "/company" }
];

/** This app's own sign-in and sign-up, so dev, staging and previews sign in where they're
 *  served; resolved where they're rendered. */
export const LOGIN = "/login";
export const SIGNUP = "/signup";

export const FOOTER: { title: string; links: SiteLink[] }[] = [
	{
		title: "Product",
		links: [
			{ label: "Compare", href: "/compare" },
			{ label: "Changelog", href: BLOG, external: true },
			{
				label: "Roadmap",
				href: "https://tangled.org/@tangled.org/core/issues",
				external: true
			}
		]
	},
	{
		title: "Resources",
		links: [
			{ label: "Blog", href: BLOG, external: true },
			{ label: "Docs", href: DOCS, external: true },
			{ label: "Source", href: "https://tangled.org/@tangled.org/core", external: true },
			{ label: "Status", href: "https://status.tangled.org", external: true, status: true }
		]
	},
	{
		title: "Company",
		links: [
			{ label: "About", href: "/company" },
			{ label: "Contact", href: `mailto:${CONTACT}`, copy: CONTACT }
		]
	},
	{
		title: "Social",
		links: [
			{ label: "Discord", href: "https://chat.tangled.org", external: true },
			{ label: "IRC", href: "https://web.libera.chat/#tangled", external: true },
			{ label: "Bluesky", href: "https://bsky.app/profile/tangled.org", external: true },
			{ label: "Twitter / X", href: "https://x.com/tangled_org", external: true }
		]
	}
];

export const LEGAL: SiteLink[] = [
	{ label: "Terms of Service", href: "/terms" },
	{ label: "Privacy Policy", href: "/privacy" }
];
