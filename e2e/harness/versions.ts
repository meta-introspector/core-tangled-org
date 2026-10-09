import { config } from "./config";
import { get, partsOf, until, xrpc } from "./net";

// listCobVersions 400s on anything outside knot_cobs::social_collections
const COBS = new Set([
	"org.tangled.track.ticket",
	"org.tangled.feed.comment",
	"org.tangled.feed.reaction",
	"org.tangled.label.definition",
	"org.tangled.review.patch",
	"org.tangled.repo.manifest"
]);

export const isCob = (uri: string) => COBS.has(partsOf(uri).collection);

export interface Version {
	cid?: string;
	changeId: string;
	editor: string;
}

// knot2 only serves this as sh.tangled, org.tangled gets a 404
export const versionsOf = async (uri: string) => {
	const { status, body } = await get(
		xrpc(config.knotUrl, "sh.tangled.repo.listCobVersions", { uri, limit: "500" })
	);
	return { status, body, versions: (status === 200 ? body.versions : []) as Version[] };
};

const listed = (versions: Version[]) =>
	versions.map((version) => `${version.cid ?? "erased"} by ${version.editor}`).join(", ") ||
	"no versions";

// no uri before a create, and a chosen rkey like a label slug 404s
export const versionsBefore = async (uri?: string): Promise<Version[]> =>
	uri && isCob(uri)
		? until(
				`the knot should list the versions of ${uri} before the write`,
				10_000,
				async () => {
					const { status, body, versions } = await versionsOf(uri);
					return [
						status === 200 || status === 404,
						`it answered ${status} ${JSON.stringify(body)}`,
						versions
					];
				}
			)
		: [];

interface Expected {
	// left out for records the knot wrote itself, so the check skips it
	editor?: string;
	// without a read from before the write, only the newest version gets checked
	had?: Version[];
}

// resolves with the versions so the git check reads the same chain
export const checkVersions = (
	{ uri, cid }: { uri: string; cid?: string },
	{ editor, had }: Expected
) => {
	const count = had ? `${had.length + 1} versions` : "versions";
	const by = editor ? ` by ${editor}` : "";
	return until<Version[]>(
		`the knot should list ${count} of ${uri}, the newest ${cid ?? "erased"}${by}`,
		10_000,
		async () => {
			const { status, body, versions } = await versionsOf(uri);
			if (status !== 200) return [false, `it answered ${status} ${JSON.stringify(body)}`];
			const last = versions.at(-1);
			const grew =
				!had ||
				(versions.length === had.length + 1 &&
					had.every((version, at) => versions[at].changeId === version.changeId));
			const newest = last?.cid === cid && (!editor || last?.editor === editor);
			const before = had?.length ? `, before the write it listed ${listed(had)}` : "";
			return [grew && newest, `it lists ${listed(versions)}${before}`, versions];
		}
	);
};
