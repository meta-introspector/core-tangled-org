// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { APIRoute } from "astro";
import { getPosts, postMarkdown } from "../lib/posts";

// every post in one file, newest first, for tools that take a single document
export const GET: APIRoute = async ({ site }) => {
	const posts = await getPosts();
	const body = posts.map((post) => postMarkdown(post, site!)).join("\n---\n\n");
	return new Response(body, { headers: { "content-type": "text/plain; charset=utf-8" } });
};
