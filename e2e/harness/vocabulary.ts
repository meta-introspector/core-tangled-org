import type { Locator, Page } from "@playwright/test";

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

// a push changes this, the page never writes it
export const refsId = record("org.tangled.git.refs");

// a pull is a ticket too, its own slot so one flow can hold an issue and a pull at once
// the page also fires subscribe and attest writes on its own, the flow has to let them through
export const ticketId = record("org.tangled.track.ticket");
export const pullId = record("org.tangled.track.ticket");
export const patchId = record("org.tangled.review.patch");

// a refused write never fills its slot, so the refusal gets its own
export const refusedTicketId = record("org.tangled.track.ticket");

export const commentId = record("org.tangled.feed.comment");
export const subscriptionId = record("org.tangled.feed.subscription");
export const attestationId = record("org.tangled.graph.attestation");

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
	repo: Repo;
	upstream: Repo;
	pushed: { sha: string; branch: string };
	get: (slot: Slot) => Written;
	set: (slot: Slot, written: Written) => void;
	adopt: (slot: Slot, written: Written) => void;
	adoptRepo: (made: { did: Did; name: string }) => void;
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
export const text = (words: string) => target(`text ${words}`, (page) => page.getByText(words));
export const not = (what: Target): Target => ({
	...what,
	describe: `no ${what.describe}`,
	absent: true
});

// the cast works because the builders only call getBy methods, which a locator has too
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

export const mergeButton = button("Rebase & merge");

export const moreActionsOn = (what: "issue" | "pull request") =>
	button(`More actions for this ${what}`);
export const moreActions = moreActionsOn("issue");

export const menuItem = (name: string) =>
	target(`menu item ${name}`, (tab) => tab.getByRole("menuitem", { name, exact: true }));

export const confirmDelete = target("confirm delete", (tab) =>
	tab.getByRole("dialog").getByRole("button", { name: "Delete", exact: true })
);

export const commentMenu = target("the comment's menu", (tab, ctx) =>
	tab.getByRole("button", { name: `More actions for ${ctx.actor.handle}'s comment`, exact: true })
);

// exact, or a substring also finds the commit messages
export const heading = (name: string) =>
	target(`heading ${name}`, (tab) => tab.getByRole("heading", { name, exact: true }));

export const exactLink = (name: string | ((ctx: Ctx) => string)) =>
	target(`the link ${typeof name === "string" ? name : "to the repo"}`, (tab, ctx) =>
		tab.getByRole("link", { name: typeof name === "string" ? name : name(ctx), exact: true })
	);

// one save bar at the top and one at the bottom, so take the first
export const saveButton = target("the Save button", (tab) =>
	tab.getByRole("button", { name: "Save", exact: true }).first()
);

export const unsaved = target("the unsaved changes note", (tab) =>
	tab.getByText("Unsaved changes").first()
);

// scoped to the modal, the page says Delete repository twice
export const dialogButton = (name: string) =>
	target(`dialog button ${name}`, (tab) =>
		tab.getByRole("dialog").getByRole("button", { name, exact: true })
	);

export const nameField = target("the repo name field", (tab, ctx) =>
	tab.getByPlaceholder(ctx.repo.name)
);

export const openDelete = target("the delete button on the page", (tab) =>
	tab.getByRole("main").getByRole("button", { name: "Delete repository", exact: true })
);

// sveltekit's route announcer is an alert too, so leave it out
export const alerts = target("the page's alerts", (tab) =>
	tab.locator("[role=alert]:not(#svelte-announcer)")
);

export const refusal = (words: string | RegExp) =>
	target(`the refusal saying ${words}`, (tab) =>
		tab.getByRole("alert").filter({ hasText: words })
	);

export const refusedByPolicy = (policy: string) =>
	target("the refusal in the form", (tab) =>
		tab.getByRole("alert").filter({ hasText: `where contribution policy is ${policy}` })
	);

// issues and pulls say different words in the comment box
export const discussion = placeholder("Add to the discussion. Markdown is supported.");
export const pullDiscussion = placeholder("Write your comment here");

export const triage = "triage";
export const triageToken = { $type: "org.tangled.label.defs#labelToken", key: triage };
export const editLabels = button("Edit labels");
export const labelOption = target("the triage option", (tab) =>
	tab.getByRole("option", { name: triage, exact: true })
);
// the open picker lists the same word too, so scope to the sidebar
export const triageChip = target("the triage chip", (tab) =>
	tab.getByRole("list", { name: "Labels" }).getByRole("link", { name: triage })
);

// the count link has no accessible name, only the number
export const starCount = target("star count", (tab, ctx) =>
	tab.locator(`a[href$="${ctx.repo.path}/stars"]`)
);

export const topic = "e2e-topic";
export const topicChip = target("the topic chip", (tab) => tab.getByText(topic, { exact: true }));

// the page says Vouch twice, so scope to this dialog
export const vouchDialog = target("the vouch dialog", (tab) => tab.getByRole("dialog"));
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
