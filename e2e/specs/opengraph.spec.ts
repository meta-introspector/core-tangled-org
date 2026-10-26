import { expect } from "@playwright/test";
import { fetch } from "undici";

import { config, seeded } from "../harness/config";
import {
	bobbin,
	type Ctx,
	flow,
	hydrant,
	page,
	patchId,
	pds,
	pullId,
	starId,
	testid,
	through,
	ticketId,
	type Where
} from "../harness/flow";
import { dispatcher, get, stamp, until } from "../harness/net";
import { branches, onBranches, remember, theOwner } from "../harness/shared";

type Card = Record<string, unknown>;

interface Preview {
	status: number;
	tags: Record<string, string[]>;
	card?: Card;
}

const entities: Record<string, string> = {
	"&amp;": "&",
	"&quot;": '"',
	"&#39;": "'",
	"&lt;": "<",
	"&gt;": ">"
};
const unescaped = (value: string) => value.replace(/&(amp|quot|#39|lt|gt);/g, (it) => entities[it]);

// what a crawler reads: the server html, no script runs
const previewOf = async (path: string): Promise<Preview> => {
	const { status, body } = await get(`${config.webUrl}${path}`);
	const tags: Record<string, string[]> = {};
	for (const [, key, value] of String(body).matchAll(
		/<meta (?:property|name)="([^"]+)" content="([^"]*)"/g
	))
		(tags[key] ??= []).push(unescaped(value));
	const image = tags["og:image"]?.[0] ?? "";
	const card = image.startsWith(`${config.ogreUrl}/card?payload=`)
		? (JSON.parse(
				Buffer.from(new URL(image).searchParams.get("payload")!, "base64url").toString()
			) as Card)
		: undefined;
	return { status, tags, card };
};

const one = (preview: Preview, key: string) => {
	expect(preview.tags[key], `the page should say ${key} exactly once`).toHaveLength(1);
	return preview.tags[key][0];
};

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

// the header is enough to tell a real card from an error page, the payload says what is on it
const rendered = async (preview: Preview) => {
	const url = one(preview, "og:image");
	expect(one(preview, "twitter:image")).toBe(url);
	expect(one(preview, "twitter:card")).toBe("summary_large_image");
	const response = await fetch(url, { dispatcher, signal: AbortSignal.timeout(30_000) });
	const bytes = Buffer.from(await response.arrayBuffer());
	expect(response.status, `ogre answered ${bytes.toString().slice(0, 300)}`).toBe(200);
	expect(response.headers.get("content-type")).toBe("image/png");
	expect(bytes.subarray(0, 8).equals(PNG), "the card should be a png").toBe(true);
	const size = [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
	expect(size).toEqual([1200, 630]);
	expect([one(preview, "og:image:width"), one(preview, "og:image:height")]).toEqual(
		size.map(String)
	);
	return bytes;
};

const cards = new WeakMap<Ctx, Buffer[]>();
const renders = (ctx: Ctx) => cards.get(ctx) ?? [];

// a cold page can miss stats and languages, ssr only waits a moment for them. keep asking until they show up
const previews =
	(
		at: Where,
		what: string,
		card: (ctx: Ctx) => Card,
		more?: (preview: Preview, ctx: Ctx) => void
	) =>
	async (ctx: Ctx) => {
		const path = at.path(ctx);
		const wanted = card(ctx);
		const preview = await until(`the preview of ${path} should ${what}`, 30_000, async () => {
			const seen = await previewOf(path);
			const matches = seen.status === 200 && !!seen.card && isLike(seen.card, wanted);
			return [
				matches,
				`it answered ${seen.status} with ${JSON.stringify(seen.card ?? seen.tags["og:image"])}`,
				seen
			];
		});
		// the web is plain http behind caddy in this stack, the scheme isn't worth comparing, just the host
		expect(new URL(String(preview.card?.avatarUrl)).host).toBe(new URL(config.webUrl).host);
		more?.(preview, ctx);
		const bytes = await rendered(preview);
		expect(
			renders(ctx).some((earlier) => earlier.equals(bytes)),
			"the card should look different from the one before"
		).toBe(false);
		cards.set(ctx, [...renders(ctx), bytes]);
	};

const isLike = (seen: Card, wanted: Card): boolean =>
	Object.entries(wanted).every(([key, value]) =>
		typeof value === "function"
			? value(seen[key])
			: value === undefined
				? seen[key] === undefined
				: seen[key] === value
	);

const repoCard = (more: Card) => (ctx: Ctx) => ({
	type: "repository",
	repoName: ctx.repo.name,
	ownerHandle: theOwner(ctx).handle,
	...more
});

const titled = (title: (ctx: Ctx) => string) => (preview: Preview, ctx: Ctx) => {
	expect(one(preview, "og:title")).toBe(title(ctx));
	expect(one(preview, "twitter:title")).toBe(title(ctx));
};

const GO = "#00ADD8";
const PYTHON = "#3572A5";
type Language = { color: string; percentage: number };
const goOverPython = (languages?: Language[]) => {
	const share = (color: string) => languages?.find((l) => l.color === color)?.percentage ?? 0;
	return languages?.length === 2 && share(GO) > share(PYTHON) && share(PYTHON) > 0;
};
const code = {
	"cmd/main.go": `package main\n\nimport "fmt"\n\nfunc main() {\n${'\tfmt.Println("hello from go")\n'.repeat(30)}}\n`,
	"tool.py": 'print("hello from python")\n'
};

flow("a repo's link preview shows its languages once code is pushed")
	.actor("owner")
	.step("remember the owner", remember("owner"))
	.repo()
	.step(
		"the preview has no languages yet",
		previews(
			page.repo,
			"show an empty repo",
			repoCard({ stars: 0, issues: 0, pulls: 0, languages: undefined }),
			titled((ctx) => `${ctx.repo.name} by ${ctx.actor.handle} · Tangled`)
		)
	)
	.push(code)
	.mirrored()
	.step(
		"the preview shows go and python, go the larger",
		previews(page.repo, "show go and python", repoCard({ languages: goOverPython }))
	);

const starsTheRepo = (ctx: Ctx) => ({
	record: { subject: { $type: "org.tangled.feed.star#repo", identity: ctx.repo.did } }
});

onBranches("a repo's link preview counts its stars, open issues and open pulls")
	.step("remember the owner", remember("owner"))
	.step(
		"the preview counts nothing",
		previews(page.repo, "count nothing", repoCard({ stars: 0, issues: 0, pulls: 0 }))
	)
	.ticket(ticketId)
	.pull(pullId, patchId, branches)
	.step(
		"the preview counts the issue and the pull",
		previews(
			page.repo,
			"count one issue and one pull",
			repoCard({ stars: 0, issues: 1, pulls: 1 })
		)
	)
	.actor("fan")
	.open(page.repo)
	.click(testid("star", { starred: "false" }))
	.sends(starId, pds, starsTheRepo, "create")
	.trace(starId, through(pds, hydrant, bobbin))
	.step(
		"the preview counts the star",
		previews(page.repo, "count one star", repoCard({ stars: 1, issues: 1, pulls: 1 }))
	);

const issueTitle = "the card should say this";
const pullTitle = "and this one too";

onBranches("an issue's and a pull's link previews name them")
	.ticket(ticketId, { title: issueTitle })
	.pull(pullId, patchId, { ...branches, title: pullTitle })
	.step(
		"the issue's preview names it",
		previews(
			page.issue(ticketId),
			"name the issue",
			(ctx) => ({
				type: "issue",
				title: issueTitle,
				status: "open",
				authorHandle: ctx.actor.handle,
				repoName: ctx.repo.name,
				ownerHandle: ctx.actor.handle
			}),
			(preview, ctx) => {
				titled((c) => `${issueTitle} · ${c.repo.name} · Tangled`)(preview, ctx);
				expect(one(preview, "og:type")).toBe("article");
			}
		)
	)
	.step(
		"the pull's preview names it",
		previews(
			page.pull(pullId),
			"name the pull",
			(ctx) => ({
				type: "pullRequest",
				title: pullTitle,
				status: "open",
				authorHandle: ctx.actor.handle,
				repoName: ctx.repo.name,
				ownerHandle: ctx.actor.handle
			}),
			(preview) => expect(one(preview, "og:type")).toBe("article")
		)
	);

flow("a profile's link preview counts its repos")
	.actor("owner")
	.repo()
	.step(
		"the profile's preview counts the repo",
		previews(
			page.profile,
			"count one repo",
			(ctx) => ({
				type: "profile",
				handle: ctx.actor.handle,
				repos: 1,
				stars: 0,
				followers: 0
			}),
			(preview, ctx) => {
				titled((c) => `${c.actor.handle} (@${c.actor.handle}) · Tangled`)(preview, ctx);
				expect(one(preview, "og:type")).toBe("profile");
			}
		)
	);

flow("a missing repo's link preview names nothing")
	.actor(seeded.alice)
	.step("the preview of a repo that isn't there has no card", async (ctx) => {
		const name = `e2e-missing-${stamp()}`;
		const preview = await previewOf(`/${ctx.actor.handle}/${name}`);
		expect(preview.status).toBe(404);
		expect(preview.card).toBeUndefined();
		expect(JSON.stringify(preview.tags)).not.toContain(name);
	});
