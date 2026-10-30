// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import { experimental_AstroContainer as AstroContainer } from "astro/container";
import { loadRenderers } from "astro:container";
import { render } from "astro:content";
import { getContainerRenderer as mdxRenderer } from "@astrojs/mdx/container-renderer";
import { getContainerRenderer as svelteRenderer } from "@astrojs/svelte/container-renderer";
import { postPath, type Post } from "./posts";

// one container for the whole build: feed.xml and feed.json both render every post
let container: Promise<AstroContainer> | undefined;
const getContainer = () =>
	(container ??= loadRenderers([svelteRenderer(), mdxRenderer()]).then(
		(renderers) => AstroContainer.create({ renderers }),
	));

// a post's body as html for the feeds, rendered the way its page renders it and
// then made to stand on its own in a feed reader, which has none of the site's
// css or js: an .mdx post's interactive diagrams (its islands) become a link to
// the page, scoped styles and scripts go, and root-relative urls are made
// absolute, since readers resolve them against the feed, if at all
export const postHtml = async (post: Post, site: URL): Promise<string> => {
	const { Content } = await render(post);
	const html = await (await getContainer()).renderToString(Content);
	const url = new URL(postPath(post), site).href;
	const { image } = post.data;
	const hero = image
		? `<p><img src="${image}" alt="" width="1200" height="630"></p>\n`
		: "";
	const body = html
		.replace(
			/<astro-island\b[\s\S]*?<\/astro-island>/g,
			`<p><em><a href="${url}">See the animated illustration on our website.</a></em></p>`,
		)
		.replace(/<(script|style)\b[\s\S]*?<\/\1>/g, "")
		.replace(/<link\b[^>]*>/g, "")
		.replace(/\s(?:data-astro-[\w-]+|aria-hidden)(?:="[^"]*")?/g, "")
		.replace(
			/\s(href|src)="\/(?!\/)/g,
			(_, attr) => ` ${attr}="${new URL("/", site).href}`,
		);
	return hero + body.trim();
};
