import { decode } from "@atcute/cbor";
import { CODEC_DCBOR, createSync, toString as cidString } from "@atcute/cid";
import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { realpath } from "node:fs/promises";
import type { Socket } from "node:net";
import { createInterface } from "node:readline";
import { promisify } from "node:util";

import { config } from "./config";
import { partsOf, until } from "./net";
import { versionsOf, type Version } from "./versions";

const exec = promisify(execFile);

const GIT_IMAGE = process.env.E2E_GIT_IMAGE ?? "docker.io/alpine/git";

const installed = (program: string) =>
	exec(program, ["--version"]).then(
		() => true,
		() => false
	);

type Knot = { scan: string } | { engine: string; container: string; scan: string };

const findKnot = async (): Promise<Knot> => {
	// outside a container the knot's repos sit on this disk, so E2E_KNOT_SCAN points straight at them
	const own = process.env.E2E_KNOT_SCAN;
	if (own) return { scan: own };
	const engine = process.env.E2E_ENGINE ?? ((await installed("podman")) ? "podman" : "docker");
	const root = await realpath("..");
	const listed = await exec(engine, [
		"ps",
		"-q",
		"--filter",
		"label=com.docker.compose.service=knot2",
		"--filter",
		`label=com.docker.compose.project.working_dir=${root}`
	]);
	const container = process.env.E2E_KNOT_CONTAINER ?? listed.stdout.trim().split("\n")[0];
	if (!container)
		throw new Error(
			`${engine} should be running a knot2 container from the compose project in ${root} but lists none, set E2E_KNOT_CONTAINER for a knot started some other way`
		);
	const { stdout } = await exec(engine, [
		"inspect",
		"--format",
		"{{range .Config.Env}}{{println .}}{{end}}",
		container
	]);
	const scan = /^KNOT_SCAN_PATH=(.+)$/m.exec(stdout)?.[1];
	if (!scan)
		throw new Error(`the knot container ${container} should set KNOT_SCAN_PATH but doesn't`);
	return { engine, container, scan };
};

const shardOf = (did: string) => {
	const [, method, ...rest] = did.split(":");
	const id = rest.join(":");
	return `${method}/${id.slice(0, 2)}/${id.slice(2)}`;
};

// one line in, "end" out, so one container serves every check
const LOOP = `check() {
	set -eu
	cd "$1"
	tip=$(git rev-parse -q --verify "refs/atproto/commits/v1^{commit}") || { echo missing; return 0; }
	for change in $(git log --format=%H "$tip" -- "$2"); do
		echo "change $change"
	done
	if git cat-file -e "$tip:$2" 2>/dev/null; then
		echo "record $(git cat-file blob "$tip:$2" | base64 | tr -d '\\n')"
	fi
}
while read -r repo path; do
	(check "$repo" "$path") 2>&1 || echo "failed $?"
	echo end
done
`;

interface Asked {
	lines: string[];
	done: (lines: string[]) => void;
	fail: (cause: Error) => void;
}

// the knot's repos are owned by another user, so git refuses them without safe.directory
const SAFE_DIRECTORY = {
	GIT_CONFIG_COUNT: "1",
	GIT_CONFIG_KEY_0: "safe.directory",
	GIT_CONFIG_VALUE_0: "*"
};

const spawnGit = (box: Knot) =>
	"engine" in box
		? spawn(
				box.engine,
				[
					"run",
					"-i",
					"--rm",
					"--network=none",
					`--volumes-from=${box.container}:ro`,
					...Object.entries(SAFE_DIRECTORY).map(
						([key, value]) => `--env=${key}=${value}`
					),
					"--entrypoint=sh",
					GIT_IMAGE,
					"-c",
					LOOP
				],
				{ stdio: ["pipe", "pipe", "pipe"] }
			)
		: spawn("sh", ["-c", LOOP], {
				env: { ...process.env, ...SAFE_DIRECTORY },
				stdio: ["pipe", "pipe", "pipe"]
			});

const startHelper = async () => {
	const box = await findKnot();
	const child = spawnGit(box);
	// the loop only ends when stdin closes, and --rm cleans the container up then
	const answers = child.stdout as unknown as Socket;
	child.unref();
	for (const pipe of [child.stdin, child.stdout, child.stderr])
		(pipe as unknown as Socket).unref();
	const waiting: Asked[] = [];
	let said = "";
	child.stderr.on("data", (chunk) => (said = (said + chunk).slice(-2000)));
	createInterface({ input: child.stdout }).on("line", (line) => {
		const asked = waiting[0];
		if (!asked) return;
		if (line !== "end") return void asked.lines.push(line);
		waiting.shift();
		if (waiting.length === 0) answers.unref();
		asked.done(asked.lines);
	});
	const ended = new Promise<Error>((resolve) => {
		const gone = (why: string) => resolve(new Error(`the git helper ${why}: ${said.trim()}`));
		child.on("error", (cause) => gone(cause.message));
		child.on("exit", (code) => gone(`exited with ${code}`));
	});
	void ended.then((cause) => {
		helper = undefined;
		for (const asked of waiting.splice(0)) asked.fail(cause);
	});
	return {
		scan: box.scan,
		ask: (line: string) =>
			new Promise<string[]>((done, fail) => {
				answers.ref();
				waiting.push({ lines: [], done, fail });
				child.stdin.write(`${line}\n`);
			})
	};
};

let helper: ReturnType<typeof startHelper> | undefined;

interface RecordInGit {
	// newest first, like git log
	changes: string[];
	record?: Buffer;
}

// mirrors knot_cob2::Address::path: record/<nsid>/<first sha256 byte of the rkey>/<rkey>
const pathOf = (collection: string, rkey: string) =>
	`record/${collection}/${createHash("sha256").update(rkey).digest("hex").slice(0, 2)}/${rkey}`;

// the knot hides its chain from reads, so read the disk
const recordInGit = async (repoDid: string, path: string): Promise<RecordInGit | undefined> => {
	const git = await (helper ??= startHelper());
	const lines = await git.ask(`${git.scan}/${shardOf(repoDid)} ${path}`);
	if (lines[0] === "missing") return undefined;
	if (lines.some((line) => line.startsWith("failed ")))
		throw new Error(`git couldn't read ${path} on refs/atproto/commits/v1: ${lines.join(" ")}`);
	const field = (name: string) =>
		lines
			.filter((line) => line.startsWith(`${name} `))
			.map((line) => line.slice(name.length + 1));
	const record = field("record")[0];
	return {
		changes: field("change"),
		record: record === undefined ? undefined : Buffer.from(record, "base64")
	};
};

const cidOf = (bytes: Buffer) => cidString(createSync(CODEC_DCBOR, bytes));

const isTombstone = (bytes: Buffer) =>
	(decode(bytes) as { $type?: unknown }).$type === "org.tangled.cob.tombstone";

// a cid of undefined means the record was deleted, so its path ends in a tombstone
const gitDisagrees = async (
	{ uri, cid }: { uri: string; cid?: string },
	versions: Version[]
): Promise<string | undefined> => {
	const { repo, collection, rkey } = partsOf(uri);
	const path = pathOf(collection, rkey);
	const found = await recordInGit(repo, path);
	if (!found) return "there is no refs/atproto/commits/v1";
	const walked = [...found.changes].reverse().join(" ");
	const listed = versions.map((version) => version.changeId).join(" ");
	if (walked !== listed)
		return `git log of ${path} lists ${walked} but listRecordVersions lists ${listed}`;
	if (!found.record) return `the tip of refs/atproto/commits/v1 holds nothing at ${path}`;
	if (cid === undefined)
		return isTombstone(found.record)
			? undefined
			: `the tip of refs/atproto/commits/v1 should hold a tombstone at ${path}`;
	const hashed = cidOf(found.record);
	return hashed === cid
		? undefined
		: `the record at ${path} on refs/atproto/commits/v1 hashes to ${hashed} but the write answered ${cid}`;
};

// versions are read again only when git disagrees, because a write can land between reads
export const checkGit = (written: { uri: string; cid?: string }, read: Version[]) => {
	let versions: Version[] | undefined = read;
	return until(
		`refs/atproto/commits/v1 should end ${written.uri} at ${written.cid ?? "a tombstone"}`,
		10_000,
		async () => {
			versions ??= (await versionsOf(written.uri)).versions;
			const problem = await gitDisagrees(written, versions);
			versions = undefined;
			return [!problem, problem ?? ""];
		}
	);
};
