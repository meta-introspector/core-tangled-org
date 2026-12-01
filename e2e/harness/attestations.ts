import { expect } from "@playwright/test";

import { pocketRecord } from "./api";
import { config, type Account } from "./config";
import { ok, type Written } from "./net";
import type { Run } from "./run";
import { knot, lookBefore, pds, settle } from "./services";
import type { Held } from "./tabs";
import { versionsOf } from "./versions";
import { attestationId, manifestId, record, type Ctx, type Slot } from "./vocabulary";

// an attestation is a record in its author's own repo, and the run erases a slot's records as
// the first account to write it, so each account gets a slot of its own
const slots = new Map<string, Slot>();
const attestationBy = ({ name }: Account) => {
	const slot = slots.get(name) ?? record(attestationId.nsid);
	slots.set(name, slot);
	return slot;
};

const privateRepos = new Set<string>();
export const skipsPdsAttestationsFor = (repoDid: string) => void privateRepos.add(repoDid);

// once the knot takes a public manifest the page attests the repo's writes on the pds again
export const notesPublication = (held: Held) => {
	if (held.body?.collection === manifestId.nsid && held.body.record?.visibility === "public")
		privateRepos.delete(held.body.repo);
};

export const isAttested = (held: Held) =>
	held.host === knot.host && held.method !== "delete" && !privateRepos.has(held.body?.repo);

// the page attests every knot write by itself, so tracing one has to claim that put too
export const claimAttestation = async (run: Run, written: Written) => {
	const slot = attestationBy(run.actor);
	// two knot writes in a row put two attestations in the queue, so take the one naming this write
	const held = await run.hold(
		slot,
		(body) =>
			body.record?.subject?.uri === written.uri && body.record?.subject?.cid === written.cid
	);
	expect(held.host, "the attestation should go to the pds").toBe(pds.host);
	expect(held.method, "the attestation should be a put").toBe("put");

	// the same version can come back under a newer change, so the newest match is the one just made
	const { versions } = await versionsOf(written.uri);
	const change = versions.filter((version) => version.cid === written.cid).at(-1)?.changeId;
	expect(
		change,
		`the knot should list ${written.cid} among the versions of ${written.uri}`
	).toBeDefined();
	expect(held.body.record, "the attestation should name the knot's change").toMatchObject({
		$type: attestationId.nsid,
		subject: { uri: written.uri, cid: written.cid },
		change
	});

	const before = { ...(await lookBefore([pds], held)), released: Date.now() };
	const attestation = await run.release(slot, held);
	await settle(attestation, [pds], run.actor, attestationId.nsid, held.method, before);
};

const pocketPuts = new WeakMap<Ctx, Map<string, string>>();
const pocketPutUrl = new URL("/xrpc/com.bad-example.pocket.putRecord", config.bobbinUrl).href;

export const watchPocketAttestations = async (ctx: Ctx) => {
	const writes = new Map<string, string>();
	pocketPuts.set(ctx, writes);
	ctx.page.on("response", (response) => {
		if (response.url() !== pocketPutUrl || !response.ok()) return;
		const request = response.request();
		if (request.method() !== "POST") return;
		const put = request.postDataJSON();
		if (put?.collection === attestationId.nsid)
			writes.set(`${put.record?.subject?.uri} ${put.record?.subject?.cid}`, put.rkey);
	});
};

export const pocketAttested = (slot: Slot) => async (ctx: Ctx) => {
	const subject = ctx.get(slot);
	const writes = pocketPuts.get(ctx);
	if (!writes) throw new Error("not watching the browser's pocket responses");
	const key = `${subject.uri} ${subject.cid}`;
	await expect
		.poll(() => writes.get(key), {
			message: `pocket should acknowledge ${key}`,
			timeout: 30_000
		})
		.toBeTruthy();
	const stored = await pocketRecord(ctx.actor, attestationId.nsid, writes.get(key)!);
	expect(ok("pocket getRecord", stored).value).toMatchObject({
		$type: attestationId.nsid,
		subject
	});
};
