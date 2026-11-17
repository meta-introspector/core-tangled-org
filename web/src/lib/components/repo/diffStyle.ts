import type { Cookies } from "@sveltejs/kit";
import type { DiffStyle } from "#lib/components/repo/pierre.ts";

export const parseDiffStyle = (raw: string | null | undefined): DiffStyle | undefined =>
	raw === "unified" || raw === "split" ? raw : undefined;

export const cookieDiffStyle = (cookies: Pick<Cookies, "get">): DiffStyle | undefined =>
	parseDiffStyle(cookies.get("tangled.diffStyle"));
