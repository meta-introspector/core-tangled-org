import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import {
	avatarSource,
	githubCookies,
	githubEnv,
	GitHubUpstreamError,
	noStore,
	sessionToken
} from "#lib/server/github/index.ts";

const MAX_BYTES = 1_000_000;
const ALLOWED_TYPES = ["image/png", "image/jpeg"];

// buffered to enforce byte limit directly instead of trusting upstream content-length
const readBounded = async (body: ReadableStream<Uint8Array>) => {
	const reader = body.getReader();
	const chunks: Uint8Array[] = [];
	let total = 0;
	try {
		for (;;) {
			const { done, value } = await reader.read();
			if (done) break;
			total += value.byteLength;
			if (total > MAX_BYTES) {
				await reader.cancel();
				throw new Error("Avatar too large");
			}
			chunks.push(value);
		}
	} finally {
		reader.releaseLock();
	}
	const out = new Uint8Array(total);
	chunks.reduce((offset, chunk) => (out.set(chunk, offset), offset + chunk.byteLength), 0);
	return out;
};

export const GET: RequestHandler = async ({ cookies, platform, fetch, url, request }) => {
	const token = await sessionToken({ cookies, url, request }, platform);
	if (!token) return json({ error: "unauthorized" }, { status: 401, headers: noStore() });
	try {
		const avatar = await avatarSource(githubEnv(platform), token, fetch);
		const image = await fetch(avatar, { redirect: "error" });
		const type = image.headers.get("content-type")?.split(";", 1)[0];
		if (
			!image.ok ||
			!ALLOWED_TYPES.includes(type ?? "") ||
			Number(image.headers.get("content-length")) > MAX_BYTES ||
			!image.body
		) {
			await image.body?.cancel();
			throw new Error("Invalid avatar response");
		}
		return new Response(await readBounded(image.body), {
			headers: noStore(
				new Headers({ "content-type": type!, "x-content-type-options": "nosniff" })
			)
		});
	} catch (cause) {
		if (cause instanceof GitHubUpstreamError && cause.status === 401) {
			githubCookies(cookies, url, request.headers).token.clear();
			return json({ error: "unauthorized" }, { status: 401, headers: noStore() });
		}
		return json({ error: "GitHub avatar unavailable" }, { status: 502, headers: noStore() });
	}
};
