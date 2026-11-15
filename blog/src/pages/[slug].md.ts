// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute, GetStaticPaths } from "astro";
import { getPosts, postMarkdown, type Post } from "../lib/posts";

interface Props {
	post: Post;
}

// every post as plain markdown at /<slug>.md, for llms and anyone who'd rather read the source
export const getStaticPaths = (async () =>
	(await getPosts()).map((post) => ({ params: { slug: post.data.slug }, props: { post } }))) satisfies GetStaticPaths;

export const GET: APIRoute<Props> = ({ props, site }) =>
	new Response(postMarkdown(props.post, site!), {
		headers: { "content-type": "text/markdown; charset=utf-8" },
	});
