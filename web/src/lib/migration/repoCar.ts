import { writeCarStream } from "@atcute/car";
import { encode, toBytes, toCidLink } from "@atcute/cbor";
import { CODEC_DCBOR, create, fromString } from "@atcute/cid";
import { MemoryBlockStore, NodeStore, NodeWrangler } from "@atcute/mst";

interface CarRecord {
	collection: string;
	rkey: string;
	value: unknown;
}

// the signature is zeros, only readers that skip verification accept it
export const buildRepoCar = async (
	did: string,
	records: readonly CarRecord[],
	{ dropRecordBlocks = false }: { dropRecordBlocks?: boolean } = {}
): Promise<Uint8Array<ArrayBuffer>> => {
	const store = new MemoryBlockStore();
	const wrangler = new NodeWrangler(new NodeStore(store));
	const recordBlocks: { cid: Uint8Array; data: Uint8Array }[] = [];

	let root: string | null = null;
	for (const { collection, rkey, value } of records) {
		const data = encode(value);
		const cid = await create(CODEC_DCBOR, data);
		recordBlocks.push({ cid: cid.bytes, data });
		root = await wrangler.putRecord(root, `${collection}/${rkey}`, toCidLink(cid));
	}

	const commit = encode({
		did,
		version: 3,
		data: root === null ? null : toCidLink(fromString(root)),
		rev: "3mockrev0000",
		prev: null,
		sig: toBytes(new Uint8Array(64))
	});
	const commitCid = await create(CODEC_DCBOR, commit);

	const treeBlocks = [...store.blocks].map(([cid, data]) => ({
		cid: fromString(cid).bytes,
		data
	}));
	const chunks = await Array.fromAsync(
		writeCarStream(
			[toCidLink(commitCid)],
			[
				{ cid: commitCid.bytes, data: commit },
				...treeBlocks,
				...(dropRecordBlocks ? [] : recordBlocks)
			]
		)
	);
	return new Uint8Array(await new Blob(chunks).arrayBuffer());
};
