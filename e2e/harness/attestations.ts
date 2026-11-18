import { expect } from "@playwright/test";

import type { Account } from "./config";
import type { Written } from "./net";
import type { Run } from "./run";
import { knot, lookBefore, pds, settle } from "./services";
import type { Held } from "./tabs";
import { versionsOf } from "./versions";
import { attestationId, record, type Slot } from "./vocabulary";

// an attestation is a record in its author's own repo, and the run erases a slot's records as
// the first account to write it, so each account gets a slot of its own
const slots = new Map<string, Slot>();
const attestationBy = ({ name }: Account) => {
	const slot = slots.get(name) ?? record(attestationId.nsid);
	slots.set(name, slot);
	return slot;
};

const unattested = new Set<string>();
export const attestsNothingFor = (repoDid: string) => void unattested.add(repoDid);

export const isAttested = (held: Held) =>
	held.host === knot.host && held.method !== "delete" && !unattested.has(held.body?.repo);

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
