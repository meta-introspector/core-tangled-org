import { isDid, isHandle, isRecordKey } from "@atcute/lexicons/syntax";
import { json } from "@sveltejs/kit";
import { DEFAULT_INDEXNOW_HOST, submitToIndexNow } from "#lib/server/indexnow.ts";
import type { RequestHandler } from "./$types";

const allowedOrigin = `https://${DEFAULT_INDEXNOW_HOST}`;
const actor = (name: string) => isHandle(name) || isDid(name);

const readPath = (path: string): string | undefined => {
	const parts = path.slice(1).split("/");
	const [handle, repo = "", kind = "", rkey = ""] = parts;
	if (handle === "strings" && parts.length === 3 && actor(repo) && isRecordKey(kind))
		return `${path}/raw`;
	if (!actor(handle)) return;
	if (parts.length === 1) return path;
	if (!isRecordKey(repo)) return;
	if (parts.length === 2) return path;
	if (parts.length !== 4 || !isRecordKey(rkey)) return;
	if (kind === "issues") return path;
	if (kind === "pulls") return `${path}/latest`;
};

export const POST: RequestHandler = async ({ request, fetch }) => {
	const body: { urls?: unknown } | null = await request.json().catch(() => null);
	const raw = Array.isArray(body?.urls) ? body.urls : [body?.urls];
	if (raw.length === 0 || raw.length > 10) return json({ success: false }, { status: 400 });

	const readable = await Promise.all(
		Array.from(new Set(raw), async (value: unknown) => {
			if (typeof value !== "string") return;
			const target = URL.parse(value, allowedOrigin);
			if (!target || target.origin !== allowedOrigin || target.username || target.password)
				return;
			if (target.search || target.hash) return;
			const path = readPath(target.pathname);
			if (!path) return;
			// some pages stream a placeholder before they know the record exists
			const response = await fetch(new URL(path, allowedOrigin), {
				method: "HEAD",
				credentials: "omit",
				redirect: "manual"
			}).catch(() => null);
			if (response?.ok) return target.href;
		})
	);
	const urls = readable.filter((value) => value !== undefined);
	return urls.length
		? json(await submitToIndexNow(urls))
		: json({ success: false }, { status: 404 });
};
