import { ok } from "@atcute/client";
import type { Did } from "@atcute/lexicons/syntax";
import type { BobbinContext } from "$lib/api/client";
import { jsonGet } from "$lib/api/_request";
import { mainSchema as listKnotsSchema } from "$lib/api/lexicons/types/sh/tangled/knot/listKnots";
import { mainSchema as listSpindleMembersSchema } from "$lib/api/lexicons/types/sh/tangled/spindle/listMembers";
import { mainSchema as listSpindlesSchema } from "$lib/api/lexicons/types/sh/tangled/spindle/listSpindles";
import { rkeyFromUri } from "$lib/api/uri";

interface Page<T> {
	items: T[];
	cursor?: string;
}

interface RecordItem {
	uri: string;
	value: unknown;
}

const allPages = async <T>(load: (cursor?: string) => Promise<Page<T>>): Promise<T[]> => {
	const items: T[] = [];
	let cursor: string | undefined;
	do {
		const page = await load(cursor);
		items.push(...page.items);
		cursor = page.cursor || undefined;
	} while (cursor);
	return items;
};

const knotDomain = (value: unknown): string | null => {
	if (typeof value !== "object" || value === null || !("domain" in value)) return null;
	return typeof value.domain === "string" && value.domain ? value.domain : null;
};

const spindleInstance = (value: unknown): string | null => {
	if (typeof value !== "object" || value === null || !("instance" in value)) return null;
	return typeof value.instance === "string" && value.instance ? value.instance : null;
};

const targetNames = (
	owned: RecordItem[],
	memberships: RecordItem[],
	memberName: (value: unknown) => string | null
): string[] => {
	const names = new Set(owned.map((item) => rkeyFromUri(item.uri)));
	for (const item of memberships) {
		const name = memberName(item.value);
		if (name) names.add(name);
	}
	return [...names].sort((a, b) => a.localeCompare(b));
};

export const availableKnots = async (ctx: BobbinContext, did: string): Promise<string[]> => {
	const [owned, memberships] = await Promise.all([
		allPages((cursor) =>
			ok(
				ctx.xrpc.call(listKnotsSchema, {
					params: { subject: did as Did, limit: 1_000, cursor }
				})
			)
		),
		allPages((cursor) =>
			jsonGet<Page<RecordItem>>(ctx, "sh.tangled.knot.listMembers", {
				subject: did,
				limit: 1_000,
				cursor
			})
		)
	]);
	return targetNames(owned, memberships, knotDomain);
};

export const availableSpindles = async (ctx: BobbinContext, did: string): Promise<string[]> => {
	const [owned, memberships] = await Promise.all([
		allPages((cursor) =>
			ok(
				ctx.xrpc.call(listSpindlesSchema, {
					params: { subject: did as Did, limit: 1_000, cursor }
				})
			)
		),
		allPages((cursor) =>
			ok(
				ctx.xrpc.call(listSpindleMembersSchema, {
					params: { subject: did as Did, limit: 1_000, cursor }
				})
			)
		)
	]);
	return targetNames(owned, memberships, spindleInstance);
};
