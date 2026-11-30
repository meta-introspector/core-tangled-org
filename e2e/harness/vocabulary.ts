import type { Locator, Page } from "@playwright/test";

import type { Chore } from "./chores";
import type { Account } from "./config";
import type { Did } from "@atcute/lexicons/syntax";

import type { RecordNsid } from "./lexicons";
import { partsOf, stamp, type Written } from "./net";
import type { Hop } from "./services";

// declared once at module level, each run fills its own copy
export interface Slot<N extends RecordNsid = RecordNsid> {
	nsid: N;
}
export const record = <N extends RecordNsid>(nsid: N): Slot<N> => ({ nsid });

export const declarationId = record("org.tangled.repo.declaration");

export const manifestId = record("org.tangled.repo.manifest");

export const collaboratorId = record("org.tangled.graph.collaborator");

// a push changes this, the page never writes it
export const refsId = record("org.tangled.git.refs");

// a pull is a ticket too, its own slot so one flow can hold an issue and a pull at once
// the page also fires a subscribe write on its own, the flow has to let it through
export const ticketId = record("org.tangled.track.ticket");
export const pullId = record("org.tangled.track.ticket");
export const patchId = record("org.tangled.review.patch");

// a refused write never fills its slot, so the refusal gets its own
export const refusedTicketId = record("org.tangled.track.ticket");

export const commentId = record("org.tangled.feed.comment");
export const subscriptionId = record("org.tangled.feed.subscription");
export const attestationId = record("org.tangled.graph.attestation");
export const artifactId = record("org.tangled.repo.artifact");

// written to the account's own pds, not the knot
export const profileId = record("org.tangled.actor.profile");
export const starId = record("org.tangled.feed.star");
export const followId = record("org.tangled.graph.follow");
export const vouchId = record("org.tangled.graph.vouch");
export const publicKeyId = record("org.tangled.key.sshKey");

export const labelDefinitionId = record("org.tangled.label.definition");

export interface Ctx {
	actor: Account;
	page: Page;
	settle: () => Promise<void>;
	repo: Repo;
	upstream: Repo;
	// output is git push's stderr, where the knot's remote: lines land
	pushed: { sha: string; branch: string; output: string };
	get: (slot: Slot) => Written;
	set: (slot: Slot, written: Written) => void;
	adopt: (slot: Slot, written: Written) => void;
	adoptRepo: (made: { did: Did; name: string; private?: true }) => void;
	owe: (label: string, chore: Chore) => void;
}

export const rkeyOf = (ctx: Ctx, slot: Slot) => partsOf(ctx.get(slot).uri).rkey;

export type Lazy<T> = T | ((ctx: Ctx) => T);

export const resolve = <T>(value: Lazy<T>, ctx: Ctx): T =>
	typeof value === "function" ? (value as (ctx: Ctx) => T)(ctx) : value;

export interface Repo {
	did: Did;
	name: string;
	path: string;
	defaultBranch: string;
	heads: Record<string, string>;
}

export const repoAt = (
	owner: Account,
	repo: Pick<Repo, "did" | "name" | "defaultBranch"> & Partial<Pick<Repo, "heads">>
): Repo => ({ heads: {}, ...repo, path: `/${owner.handle}/${repo.name}` });

export interface Where {
	describe: string;
	path: (ctx: Ctx) => string;
}
export interface Target {
	describe: string;
	locate: (page: Page, ctx: Ctx) => Locator;
	absent?: boolean;
}

export const where = (describe: string, path: Where["path"]): Where => ({ describe, path });
export const target = (describe: string, locate: Target["locate"]): Target => ({
	describe,
	locate
});
export const button = (name: string) =>
	target(`button ${name}`, (page) => page.getByRole("button", { name, exact: true }));
export const link = (name: string) =>
	target(`link ${name}`, (page) => page.getByRole("link", { name }));
export const field = (label: string) => target(`field ${label}`, (page) => page.getByLabel(label));
export const placeholder = (hint: string) =>
	target(`field ${hint}`, (page) => page.getByPlaceholder(hint));
export const text = (words: string | RegExp) =>
	target(`text ${words}`, (page) => page.getByText(words));
// a closed dialog and a layout's hidden twin stay in the dom, so only visible ones count
export const testid = (id: string, attributes: Record<string, string | number> = {}) => {
	for (const value of Object.values(attributes))
		if (/[\u0000-\u001f]/.test(String(value)))
			throw new Error(
				`a control character in ${JSON.stringify(value)} can't be matched by a selector`
			);
	const only = Object.entries(attributes).map(
		([name, value]) => `[data-${name}=${JSON.stringify(String(value))}]`
	);
	const where = Object.entries(attributes).map(([name, value]) => `${name} ${value}`);
	return target(["testid", id, ...where].join(" "), (page) =>
		page
			.locator(`[data-testid=${JSON.stringify(id)}]${only.join("")}`)
			.filter({ visible: true })
	);
};
export const component = (name: string) =>
	target(`component ${name}`, (page) => page.locator(`[data-component=${JSON.stringify(name)}]`));
export const not = (what: Target): Target => ({
	...what,
	describe: `no ${what.describe}`,
	absent: true
});

// a locator answers getBy and locator like a page does, so the cast holds
export const within = (scope: Target, inner: Target): Target =>
	target(`${inner.describe} in ${scope.describe}`, (page, ctx) =>
		inner.locate(scope.locate(page, ctx) as unknown as Page, ctx)
	);

export const through = (...hops: Hop[]) => hops;

export const unique = (what: string) => `${what} ${stamp()}`;

// the knot only takes a put or a delete that names the version it read
export const replacing = (slot: Slot, record?: Lazy<Record<string, unknown>>) => (ctx: Ctx) => ({
	swapRecord: ctx.get(slot).cid,
	...(record ? { record: resolve(record, ctx) } : {})
});

export const mergeButton = testid("merge");
export const mergeSubmit = testid("mergeSubmit");
export type MergeStyle = "rebase" | "merge" | "squash" | "manual";
export const mergeStyle = (style: MergeStyle, usable: boolean) =>
	target(`the ${usable ? "usable" : "blocked"} ${style} merge style`, (tab) =>
		tab
			.locator(
				`[data-testid="mergeStyle"][data-style="${style}"]:${usable ? "enabled" : "disabled"}`
			)
			.filter({ visible: true })
	);

// an open issue offers to close it, a closed one to reopen it
export const issueStateButton = (state: "open" | "closed") =>
	state === "open" ? testid("requestClose") : testid("changeState");

export const moreActionsOn = (_what: "issue" | "pull request") =>
	within(component("Ticket"), testid("moreMenu"));
export const moreActions = moreActionsOn("issue");

export const menuItem = (name: string) =>
	target(`menu item ${name}`, (tab) => tab.getByRole("menuitem", { name, exact: true }));

export const confirmDelete = testid("confirm");

export const commentMenu = target("the comment's menu", (tab, ctx) =>
	within(testid("commentCard", { handle: ctx.actor.handle }), testid("moreMenu")).locate(tab, ctx)
);

// exact, or a substring also finds the commit messages
export const heading = (name: string) =>
	target(`heading ${name}`, (tab) => tab.getByRole("heading", { name, exact: true }));

export const exactLink = (name: string | ((ctx: Ctx) => string)) =>
	target(`the link ${typeof name === "string" ? name : "to the repo"}`, (tab, ctx) =>
		tab.getByRole("link", { name: typeof name === "string" ? name : name(ctx), exact: true })
	);

// one save bar at the top and one at the bottom, so take the first
export const saveButton = target("the Save button", (tab, ctx) =>
	testid("save").locate(tab, ctx).first()
);

export const unsaved = target("the unsaved changes note", (tab, ctx) =>
	testid("unsavedChanges").locate(tab, ctx).first()
);

// scoped to the modal, the page says Delete repository twice
export const dialogButton = (name: string) =>
	target(`dialog button ${name}`, (tab) =>
		tab.getByRole("dialog").getByRole("button", { name, exact: true })
	);

export const nameField = target("the repo name field", (tab) =>
	tab.locator('[data-testid="confirmName"], [data-testid="name"]').filter({ visible: true })
);

export const openDelete = testid("setConfirmDelete");

// sveltekit's route announcer is an alert too, so leave it out
export const alerts = target("the page's alerts", (tab) =>
	tab.locator("[role=alert]:not(#svelte-announcer)")
);

// check what got written and that the alert is up, not what it says
export const refusal = testid("errorAlert");
export const staleEdit = testid("staleEdit");

export const commitRow = (nth: "first" | "last" | number) =>
	target(`the ${nth} commit row`, (tab, ctx) => {
		const rows = testid("commitRow").locate(tab, ctx);
		return typeof nth === "number" ? rows.nth(nth - 1) : rows[nth]();
	});

// issues and pulls say different words in the comment box
export const discussion = testid("body");
export const pullDiscussion = testid("reviewComment");

export const triage = "triage";
export const triageToken = { $type: "org.tangled.label.defs#labelToken", key: triage };
export const editLabels = testid("editLabels");
// the value starts with a nul no selector can name, so match its end
export const createOption = target("the create option", (page) =>
	page.locator(`[data-testid="option"][data-value$="create:${triage}"]`).filter({ visible: true })
);
export const labelOption = target("the triage option", (page) =>
	page.locator('[data-testid="option"]').filter({ visible: true, hasText: triage })
);
// the open picker lists the same word too, so scope to the sidebar
export const triageChip = within(testid("labelHref"), text(triage));

// the count link has no accessible name, only the number
export const starCount = testid("starsHref");

export const topic = "e2e-topic";
export const topicChip = testid("tag", { value: topic });

// the page says Vouch twice, so scope to this dialog
export const vouchDialog = testid("vouch");
export const inVouchDialog = (name: string) => within(vouchDialog, button(name));

export const page = {
	repo: where("the repo page", (ctx) => ctx.repo.path),
	settings: where("the repo settings", (ctx) => `${ctx.repo.path}/settings`),
	profile: where("the actor's profile", (ctx) => `/${ctx.actor.handle}`),
	issues: where("the issues list", (ctx) => `${ctx.repo.path}/issues`),
	newIssue: where("the new issue form", (ctx) => `${ctx.repo.path}/issues/new`),
	pulls: where("the pulls list", (ctx) => `${ctx.repo.path}/pulls`),
	newRepo: where("the new repo form", () => "/repo/new"),
	newPull: (branches: { from: string; into: string }) =>
		where(
			"the new pull form",
			(ctx) =>
				`${ctx.repo.path}/pulls/new?sourceBranch=${branches.from}&targetBranch=${branches.into}`
		),
	pull: (ticket: Slot) =>
		where("the pull page", (ctx) => `${ctx.repo.path}/pulls/${rkeyOf(ctx, ticket)}`),
	issue: (ticket: Slot) =>
		where("the issue page", (ctx) => `${ctx.repo.path}/issues/${rkeyOf(ctx, ticket)}`)
};

export const knots = where("the knots settings", () => "/settings/knots");
export const newKnot = where("the new knot form", () => "/settings/knots/new");
export const spindles = where("the spindles settings", () => "/settings/spindles");
export const newSpindle = where("the new spindle form", () => "/settings/spindles/new");
export const profileSettings = where("the profile settings", () => "/settings");
export const keys = where("the keys settings", () => "/settings/keys");
export const keysNew = where("the new key form", () => "/settings/keys/new");

export const settingsAt = (sub: string) =>
	where(`the ${sub} settings`, (ctx) => `${ctx.repo.path}/settings/${sub}`);
export const newLabel = settingsAt("labels/new");
export const renameForm = settingsAt("rename");
export const branchesTab = where("the branches tab", (ctx) => `${ctx.repo.path}/branches`);

export const loginThen = (path: (ctx: Ctx) => string) =>
	where("the login page", (ctx) => `/login?return_url=${encodeURIComponent(path(ctx))}`);
