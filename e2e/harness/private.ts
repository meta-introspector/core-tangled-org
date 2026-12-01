import type { Did } from "@atcute/lexicons/syntax";
import { expect, type Page } from "@playwright/test";
import { knotReply, pulls, repos, tickets, tokenFor } from "./api";
import { skipsPdsAttestationsFor } from "./attestations";
import { config, type Account } from "./config";
import { push, pushAnnotatedTag } from "./git";
import { ok, request, stamp, until, xrpc } from "./net";
import type { ReadToken } from "./services";
import { patchId, pullId, testid, ticketId, type Ctx } from "./vocabulary";

const CREATE_TOKEN = "org.tangled.temp.viewer.createToken";
const bobbinDid = `did:web:${new URL(config.bobbinUrl).host}`;

export const viewerToken = async (who: Account) => {
	const minted = await request(xrpc(config.bobbinUrl, CREATE_TOKEN), {
		method: "POST",
		token: await tokenFor(who, bobbinDid, CREATE_TOKEN)
	});
	return ok("bobbin createToken", minted).token as string;
};

const shows = (
	token: string,
	what: string,
	nsid: string,
	params: Record<string, string>,
	done: (body: any) => boolean = () => true
) =>
	until(`bobbin should show the owner ${what}`, 60_000, async () => {
		const { status, body } = await request(xrpc(config.bobbinUrl, nsid, params), {
			headers: { "x-tangled-viewer": token }
		});
		return [status === 200 && done(body), `${nsid} answered ${status} ${JSON.stringify(body)}`];
	});

export const bobbinAs = async (
	who: Account | undefined,
	nsid: string,
	params: Record<string, string>
) =>
	request(
		xrpc(config.bobbinUrl, nsid, params),
		who ? { headers: { "x-tangled-viewer": await viewerToken(who) } } : {}
	);

export const privateTreeHas =
	(...paths: string[]) =>
	async ({ actor, repo }: Ctx) =>
		shows(
			await viewerToken(actor),
			`the files ${paths.join(", ")}`,
			"org.tangled.temp.git.getTree",
			{ repo: repo.did, ref: repo.defaultBranch },
			(body) =>
				paths.every((path) =>
					body.entries?.some(({ name }: { name: string }) => name === path)
				)
		);

export type PrivateRepo = {
	files: Record<string, string>;
	tag: string;
	issue: string;
} & ({ spindle?: string; unclaimed?: never } | { unclaimed: true; spindle?: never });

export const makesPrivateInTheForm = async (ctx: Ctx, spindle?: string) => {
	const name = `e2e-${stamp()}`;
	const created = ctx.page.waitForResponse((response) =>
		response.url().endsWith("/xrpc/org.tangled.repo.createRepo")
	);
	await testid("name").locate(ctx.page, ctx).fill(name);
	await ctx.page.getByRole("radio", { name: "Private" }).check();
	if (spindle) {
		await ctx.page.getByText("Advanced", { exact: true }).click();
		await ctx.page
			.locator(`input[name="spindle"][data-value=${JSON.stringify(spindle)}]`)
			.check();
	}
	await testid("submit").locate(ctx.page, ctx).click();
	const response = await created;
	expect(response.ok(), `createRepo answered ${response.status()}`).toBe(true);
	const { did } = (await response.json()) as { did: Did };
	ctx.adoptRepo({ did, name, private: true });
};

const leasesTheNewRepo = async (ctx: Ctx) => {
	await ctx.page.evaluate(
		(did) => localStorage.removeItem(`tangled.leases.${did}`),
		ctx.actor.did
	);
	const refreshed = ctx.page.waitForResponse(
		(response) =>
			response.url().endsWith("/org.tangled.space.refreshLease") &&
			response.ok() &&
			response.request().postDataJSON()?.repo === ctx.repo.did,
		{ timeout: 60_000 }
	);
	await ctx.page.goto("/");
	await refreshed;
};

export const ownsPrivateImport = (source: string) => async (ctx: Ctx) => {
	ctx.adoptRepo(await repos.createPrivate(ctx.actor, `e2e-${stamp()}`, { importFrom: source }));
	skipsPdsAttestationsFor(ctx.repo.did);
	await leasesTheNewRepo(ctx);
};

export const ownsPrivateRepo =
	({ files, tag, issue, spindle, unclaimed }: PrivateRepo) =>
	async (ctx: Ctx) => {
		const owner = ctx.actor;
		if (spindle) {
			await ctx.page.goto("/repo/new");
			await makesPrivateInTheForm(ctx, spindle);
			await ctx.page.waitForURL(new URL(ctx.repo.path, config.webUrl).href, {
				timeout: 45_000
			});
		} else {
			const make = unclaimed ? repos.createUnclaimed : repos.createPrivate;
			ctx.adoptRepo(await make(owner, `e2e-${stamp()}`));
			await leasesTheNewRepo(ctx);
		}
		const { did, name } = ctx.repo;
		skipsPdsAttestationsFor(did);
		const pushed = await push(owner, did, files);
		ctx.pushed = { ...pushed, branch: "main" };
		ctx.repo.heads.main = pushed.sha;
		await pushAnnotatedTag(owner, did, tag, `release ${tag}`);
		ctx.set(ticketId, await tickets.open(owner, did, issue));
		if (unclaimed) return;

		const token = await viewerToken(owner);
		await shows(token, "the repo", "org.tangled.temp.repo.getRepoByName", {
			owner: owner.did,
			name
		});
		await shows(
			token,
			"main at the push",
			"org.tangled.temp.git.getRef",
			{ repo: did, ref: "refs/heads/main" },
			(body) => body.oid === ctx.repo.heads.main
		);
		await shows(
			token,
			`the tag ${tag}`,
			"org.tangled.temp.git.listTags",
			{ repo: did, limit: "100" },
			(body) => (body.tags ?? []).some((one: { name: string }) => one.name === tag)
		);
		await shows(token, "the issue", "org.tangled.track.getTicketView", {
			uri: ctx.get(ticketId).uri
		});
	};

const GET_BLOB = "com.atproto.sync.getBlob";

export const mintBlobLink = async (who: Account, repo: string, blobCid: string, name: string) => {
	const reply = await knotReply(who, repo, "org.tangled.repo.mintLink", {
		method: GET_BLOB,
		params: { did: repo, cid: blobCid },
		download: name
	});
	const url = reply.body?.url;
	if (typeof url !== "string") return reply;
	return { ...reply, body: { ...reply.body, token: new URL(url).searchParams.get("token") } };
};

export const blobUrl = (repo: string, blobCid: string, link?: string) =>
	xrpc(config.knotUrl, GET_BLOB, { did: repo, cid: blobCid, ...(link ? { token: link } : {}) });

export const declaresRepo = async (ctx: Ctx) => repos.declare(ctx.actor, ctx.repo);

export const bobbinLetsIn =
	(who: (ctx: Ctx) => Account, allowed: boolean, within = 60_000, held?: (ctx: Ctx) => string) =>
	async (ctx: Ctx) => {
		const token = held?.(ctx) ?? (await viewerToken(who(ctx)));
		const ask = (name: string) =>
			request(
				xrpc(config.bobbinUrl, "org.tangled.temp.repo.getRepoByName", {
					owner: ctx.actor.did,
					name
				}),
				{ headers: { "x-tangled-viewer": token } }
			);
		const missing = await ask(`e2e-missing-${stamp()}`);
		const verb = allowed ? "show" : "hide";
		await until(`bobbin should ${verb} the repo to ${who(ctx).name}`, within, async () => {
			const { status, body } = await ask(ctx.repo.name);
			const hidden = status === missing.status && body?.error === missing.body?.error;
			return [
				allowed ? status === 200 : hidden,
				`getRepoByName answered ${status} ${JSON.stringify(body)}`
			];
		});
	};

export const mintReadToken = (who: Account, repo: string, lxm: string) =>
	knotReply(who, repo, "org.tangled.repo.mintToken", {
		aud: config.spindleDid,
		lxm,
		exp: Math.floor(Date.now() / 1000) + 55
	});

export const spindleReadTokens = (who: Account, repo: string): ReadToken => {
	const minted = new Map<string, { token: string; until: number }>();
	return async (lxm) => {
		const held = minted.get(lxm);
		if (held && held.until > Date.now()) return held.token;
		const reply = await mintReadToken(who, repo, lxm);
		const token = ok(`the knot minting ${who.name} a read token`, reply).token as string;
		minted.set(lxm, { token, until: Date.now() + 45_000 });
		return token;
	};
};

export interface PrivatePull {
	branch: string;
	files: Record<string, string>;
	title: string;
}

export const opensPrivatePull =
	({ branch, files, title }: PrivatePull) =>
	async (ctx: Ctx) => {
		const { actor: owner, repo } = ctx;
		repo.heads[branch] = (await push(owner, repo.did, files, { branch, base: "main" })).sha;
		const opened = await pulls.open(
			owner,
			repo.did,
			title,
			"main",
			{ base: repo.heads.main, head: repo.heads[branch] },
			branch
		);
		ctx.set(pullId, opened.ticket);
		ctx.set(patchId, opened.patch);

		const token = await viewerToken(owner);
		await shows(
			token,
			`${branch} at the push`,
			"org.tangled.temp.git.getRef",
			{ repo: repo.did, ref: `refs/heads/${branch}` },
			(body) => body.oid === repo.heads[branch]
		);
		await shows(
			token,
			"the pull's patch",
			"org.tangled.temp.review.listPatches",
			{ ticket: opened.ticket.uri, order: "asc", limit: "500" },
			(body) => (body.items ?? []).length > 0
		);
		await shows(
			token,
			"the pull in a search of its repo",
			"org.tangled.search.query",
			{ repo: repo.did, nsid: "org.tangled.track.ticket", kind: "pull", limit: "100" },
			(body) =>
				(body.hits ?? []).some((hit: { uri: string }) => hit.uri === opened.ticket.uri)
		);
	};

export const watchExternalRequests = (page: Page, allowed: ReadonlySet<string>) => {
	const sent: { origin: string; method: string; text: string }[] = [];
	page.on("request", (request) => {
		const url = new URL(request.url());
		if ((url.protocol !== "http:" && url.protocol !== "https:") || allowed.has(url.origin))
			return;
		sent.push({
			origin: url.origin,
			method: request.method(),
			text: `${request.url()}\n${request.postData() ?? ""}`.toLowerCase()
		});
	});
	return (names: string[]) => {
		const spellings = names.flatMap((name) => {
			const encoded = encodeURIComponent(name);
			return [name, encoded, encoded.replaceAll("%20", "+")].map((word) =>
				word.toLowerCase()
			);
		});
		return sent
			.filter(({ text }) => spellings.some((word) => text.includes(word)))
			.map(({ method, origin }) => `${method} ${origin}`);
	};
};
