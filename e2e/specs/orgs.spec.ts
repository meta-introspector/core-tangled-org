import { expect, test } from "@playwright/test";
import { DatabaseSync } from "node:sqlite";

import { accounts, knotRecord, pdsCall, serviceDo, tokenFor } from "../harness/api";
import { config, type Account } from "../harness/config";
import { ok, request, stamp, until, xrpc } from "../harness/net";
import { bobbin, noticesOf } from "../harness/services";

const THOST = new URL(config.tranquilUrl).host;
const TDID = `did:web:${THOST}`;
const DDID = `did:web:${new URL(config.deliberiUrl).host}`;
const REPO = "com.atproto.repo";
const SRV = "com.atproto.server";
const DELEG = "farm.tranquil.delegation";
const MEMBER = "org.tangled.org.member";
const COLLAB = "org.tangled.graph.collaborator";
const EDITOR =
	"atproto repo:*?action=create repo:*?action=update repo:*?action=delete blob:*/* rpc:*";

const tr = (nsid: string, token?: string, json?: object, q?: Record<string, string>) =>
	request(xrpc(config.tranquilUrl, nsid, q), { method: json ? "POST" : "GET", token, json });
const tOk = async (nsid: string, token?: string, json?: object, q?: Record<string, string>) =>
	ok(nsid, await tr(nsid, token, json, q));

const knot = async (tok: string, aud: string, nsid: string, json: object) => {
	const { token } = await tOk(`${SRV}.getServiceAuth`, tok, undefined, { aud, lxm: nsid });
	return ok(nsid, await request(xrpc(config.knotUrl, nsid), { method: "POST", token, json }));
};

const controlledOrgs = async (who: Account): Promise<string[]> => {
	const token = await tokenFor(who, TDID, `${DELEG}.listControlledAccounts`);
	const { accounts: rows } = await tOk("_delegation.listControlledAccounts", token);
	return rows.map((a: { did: string }) => a.did);
};

const invitedBy = (who: Account, from: string) =>
	until(`invite from ${from}`, 30_000, async () => {
		const list = await noticesOf(who);
		const hit = list.some((n) => n.type === "org_member_invited" && n.actorDid === from);
		return [hit, JSON.stringify(list)];
	});

const verifyEmail = async (who: Account) => {
	const email = `${who.name}@pds.tngl.boltless.dev`;
	const send = (m: string, json: object) =>
		serviceDo(who, config.deliberiUrl, DDID, `org.tangled.temp.account.${m}`, { json });
	ok("addEmail", await send("addEmail", { email }));
	const path = `${process.env.E2E_PC_STATE}/data/deliberi/deliberi.db`;
	const db = new DatabaseSync(path, { readOnly: true });
	const sql = "select verification_code from emails where did = ? and email = ?";
	const row = db.prepare(sql).get(who.did, email) as { verification_code: string };
	db.close();
	ok("verifyEmail", await send("verifyEmail", { token: row.verification_code }));
};

test("org membership: invite, grant, revoke, re-add, and the delegated-account limit", async () => {
	const owner = await accounts.create("owner");
	const member = await accounts.create("member");
	const n = `o-${stamp()}`;
	const acct = { email: `${n}@${THOST}`, handle: `${n}.${THOST}`, password: "Tangled-Dev9" };
	const { did: orgDid, accessJwt: tok } = await tOk(`${SRV}.createAccount`, undefined, acct);
	const createdAt = new Date().toISOString();
	const org = (nsid: string, json?: object) => tOk(nsid, tok, json);
	const membersOf = async (did: string) => (await bobbin.listMembers(did)).map((m) => m.subject);
	const rec = (col: string, rkey: string, f?: object) => {
		const body = { repo: orgDid, collection: col, rkey, record: f && { $type: col, ...f } };
		return org(`${REPO}.${f ? "putRecord" : "deleteRecord"}`, body);
	};
	const pdsPut = (w: Account, collection: string, rkey: string, record: object) =>
		pdsCall(w, `${REPO}.putRecord`, { collection, rkey, record });
	const memberStatus = async () => {
		const q = { repo: orgDid, collection: MEMBER, rkey: member.did };
		return (await tr(`${REPO}.getRecord`, undefined, undefined, q)).status;
	};
	const gateUrl = xrpc(config.delegatesUrl, "org.tangled.delegation.createAccount");
	const gateOrg = async (tag: string) => {
		const token = await tokenFor(owner, TDID, `${DELEG}.createAccount`);
		const json = { handle: `o${tag}-${stamp()}.${THOST}` };
		return request(gateUrl, { method: "POST", token, json });
	};
	const repoName = `e2e-org-repo-${stamp()}`;
	let repoDid = "";
	try {
		await verifyEmail(owner);
		const first = ok("first org", await gateOrg("a"));
		const second = ok("second org", await gateOrg("b"));
		const owned = await controlledOrgs(owner);
		expect(
			[first.did, second.did].every((d) => owned.includes(d)),
			String(owned)
		).toBe(true);
		const third = await gateOrg("c");
		expect(third.status >= 400 && third.status < 500, JSON.stringify(third.body)).toBe(true);
		expect(JSON.stringify(third.body)).toMatch(/delegated accounts/i);
		const mRec = { $type: MEMBER, role: ["member"], createdAt };
		await pdsPut(owner, MEMBER, member.did, mRec);
		await invitedBy(member, owner.did);
		expect(await membersOf(owner.did)).not.toContain(member.did);
		await rec("org.tangled.actor.profile", "self", { isOrganization: true });
		const repoReq = { name: repoName, createdAt };
		repoDid = (await knot(tok, config.knotDid, "org.tangled.repo.createRepo", repoReq)).did;
		await rec("org.tangled.repo.declaration", repoName, { repo: repoDid, createdAt });
		await bobbin.hasRepo(orgDid, repoName);

		const collab = (add: boolean) => {
			const nsid = `${REPO}.${add ? "createRecord" : "deleteRecord"}`;
			const record = add ? { $type: COLLAB, createdAt } : undefined;
			const body = { repo: repoDid, collection: COLLAB, rkey: member.did, record };
			return knot(tok, repoDid, nsid, body);
		};
		const grant = { controller_did: member.did, granted_scopes: EDITOR };
		await org("_delegation.addController", grant);
		await rec(MEMBER, member.did, { role: ["member"], createdAt });
		await collab(true);
		const collabUri = `at://${repoDid}/${COLLAB}/${member.did}`;
		expect(await knotRecord(collabUri)).toBeDefined();
		await bobbin.hasCollaborator(repoDid, member.did, true);
		await invitedBy(member, orgDid);
		expect(await controlledOrgs(member)).toContain(orgDid);
		expect(await membersOf(orgDid)).not.toContain(member.did);
		await org("_delegation.removeController", { controller_did: member.did });
		const { controllers } = await org("_delegation.listControllers");
		const active = (controllers as { did: string; isActive: boolean }[]).filter(
			(c) => c.isActive
		);
		expect(active.map((c) => c.did)).not.toContain(member.did);
		expect(await controlledOrgs(member)).not.toContain(orgDid);
		expect(await memberStatus()).toBe(200);
		expect(await membersOf(orgDid)).not.toContain(member.did);
		await pdsPut(member, `${MEMBER}Acceptance`, orgDid, {
			$type: `${MEMBER}Acceptance`,
			createdAt
		});
		await bobbin.hasMember(orgDid, member.did, "member");
		await rec(MEMBER, member.did);
		await collab(false);
		expect(await memberStatus()).not.toBe(200);
		expect(await knotRecord(collabUri)).toBeUndefined();
		await bobbin.hasMember(orgDid, member.did, false);
		await bobbin.hasCollaborator(repoDid, member.did, false);
		await rec(MEMBER, member.did, { role: ["member"], createdAt });
		await bobbin.hasMember(orgDid, member.did, "member");
	} finally {
		if (repoDid) {
			await rec("org.tangled.repo.declaration", repoName).catch(() => {});
			await knot(tok, config.knotDid, "org.tangled.repo.deleteRepo", { repo: repoDid }).catch(
				() => {}
			);
		}
		await Promise.all([owner, member].map((who) => accounts.remove(who).catch(() => {})));
	}
});
