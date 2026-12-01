import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitIndexedRecord } from "#lib/api/awaitRecord.ts";
import {
	createAuthenticatedBobbinClient,
	createBobbinClient,
	type BobbinContext
} from "#lib/api/client.ts";
import { getBrowserAuth } from "#lib/auth.svelte.ts";
import type { Main as DeclarationRecord } from "#lib/api/lexicons/types/org/tangled/repo/declaration.ts";
import { deletePocketRecord, putPocketRecord, readPocketRecord } from "#lib/api/pocket.ts";
import { fetchRepoByName } from "#lib/api/repo.ts";
import { nsidOf, type Cid, type Rkey } from "#lib/api/syntax.ts";
import { createRecord, deleteRecord, readRecord } from "#lib/api/write.ts";

export const DECLARATION_COLLECTION = nsidOf("org.tangled.repo.declaration");

// don't block public repos when pocket is down
export const nameTaken = async (
	agent: OAuthUserAgent,
	pocket: BobbinContext,
	rkey: Rkey,
	hidden: boolean
): Promise<boolean> => {
	// client without an agent doesn't put the proposed name in the owner's pds
	const bobbin = createBobbinClient({ serviceUrl: pocket.serviceUrl });
	if (await fetchRepoByName(bobbin, agent.sub, rkey)) return true;
	const held = await readPocketRecord<DeclarationRecord>(
		pocket,
		DECLARATION_COLLECTION,
		rkey
	).catch((cause: unknown) => {
		if (hidden) throw cause;
		return null;
	});
	return held !== null;
};

interface Declarations {
	read: (rkey: Rkey) => Promise<{ value: DeclarationRecord; cid?: Cid } | null>;
	add: (
		rkey: Rkey,
		value: DeclarationRecord
	) => Promise<{ undo: () => Promise<void>; indexed: () => Promise<void> }>;
	remove: (rkey: Rkey, cid?: Cid) => Promise<void>;
}

export const declarationsIn = (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	hidden: boolean
): Declarations => {
	if (hidden) {
		const pocket = createAuthenticatedBobbinClient(
			{ bobbinUrl, pocketServiceDid: getBrowserAuth()?.pocketServiceDid },
			agent
		);
		return {
			read: async (rkey) => {
				const value = await readPocketRecord<DeclarationRecord>(
					pocket,
					DECLARATION_COLLECTION,
					rkey
				);
				return value && { value };
			},
			add: async (rkey, value) => {
				await putPocketRecord(pocket, DECLARATION_COLLECTION, rkey, value);
				return {
					undo: () => deletePocketRecord(pocket, DECLARATION_COLLECTION, rkey),
					indexed: async () => {}
				};
			},
			remove: (rkey) => deletePocketRecord(pocket, DECLARATION_COLLECTION, rkey)
		};
	}
	return {
		read: async (rkey) => {
			const current = await readRecord<DeclarationRecord>(
				agent,
				DECLARATION_COLLECTION,
				rkey
			);
			return current && { value: current.value, cid: current.written?.cid };
		},
		add: async (rkey, value) => {
			const moved = await createRecord(agent, DECLARATION_COLLECTION, value, rkey);
			return {
				undo: () => deleteRecord(agent, DECLARATION_COLLECTION, rkey, moved.cid),
				indexed: () =>
					awaitIndexedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), moved)
			};
		},
		remove: (rkey, cid) => deleteRecord(agent, DECLARATION_COLLECTION, rkey, cid)
	};
};
