<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import {
		mirrorChangeId,
		toMirrorCommitDetail,
		type MirrorCommit
	} from "#lib/api/knotmirror.ts";
	import type { RepoDiff, RepoDiffDeps } from "#lib/api/repoDiff.ts";
	import CommitView from "#lib/components/repo/CommitView.svelte";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";

	const commit: MirrorCommit = {
		oid: "cfb83be66ba7c87c0213a50974e388ed22fdc174",
		parents: ["46e0de6625eb36e1ade149e4a59d580a1bb50e67"],
		tree: "fedcba9876543210fedcba9876543210fedcba98",
		author: { name: "eti", email: "eti@eti.tf", when: "2026-11-13T16:06:00Z" },
		committer: { name: "eti", email: "eti@eti.tf", when: "2026-11-13T16:06:00Z" },
		message:
			"web/components: match file names in the diff search\n\nSigned-off-by: eti <eti@eti.tf>",
		extraHeaders: [{ key: "change-id", value: "mvmppzxrqowvkvrmnsypxmoowmrzzpkl" }]
	};

	// both sides inline their text, so `fetchSides` never reaches for a blob and
	// `deps` is never touched
	const deps = { ctx: {}, git: {} } as unknown as RepoDiffDeps;

	const changed = (
		name: string,
		insertions: number,
		deletions: number,
		parts: Array<string | number>
	) => {
		const lhs: string[] = [];
		const rhs: string[] = [];
		for (const part of parts) {
			if (typeof part === "number") {
				const fill = Array.from(
					{ length: part },
					(_, i) => `\tstep(${lhs.length + i + 1});`
				);
				lhs.push(...fill);
				rhs.push(...fill);
				continue;
			}
			for (const line of part.split("\n")) {
				if (line[0] !== "+") lhs.push(line.slice(1));
				if (line[0] !== "-") rhs.push(line.slice(1));
			}
		}
		return {
			name,
			insertions,
			deletions,
			lhs: lhs.join("\n") + "\n",
			rhs: rhs.join("\n") + "\n"
		};
	};

	const side = (path: string, oid: string, content: string) => ({
		path,
		oid,
		isBinary: false,
		isSubmodule: false,
		size: content.length,
		content
	});

	const changes = [
		changed("web/src/lib/components/lines/diff.test.ts", 17, 4, [
			` import { describe, expect, it } from "vitest";
 import { parseDiffFromFile, parsePatchFiles } from "@pierre/diffs";
-import { diffRows, findDiffMatches, rowLine, rowSide } from "#lib/components/lines/diff.ts";
+import {
+	diffRows,
+	findDiffMatches,
+	findPathMatches,
+	rowLine,
+	rowSide
+} from "#lib/components/lines/diff.ts";
 
 const patch = \`diff --git a/a.ts b/a.ts
 --- a/a.ts`,
			63,
			` describe("diff search", () => {
 	it("finds matches on the side each row belongs to", () => {
 		expect(findDiffMatches("a", rows, "three", 100)).toEqual([
-			{ id: "a", row: 1, line: 3, side: "deletions", start: 0, end: 5 },
-			{ id: "a", row: 2, line: 3, side: "additions", start: 0, end: 5 },
-			{ id: "a", row: 3, line: 4, side: "additions", start: 0, end: 5 }
+			{ kind: "line", id: "a", row: 1, line: 3, side: "deletions", start: 0, end: 5 },
+			{ kind: "line", id: "a", row: 2, line: 3, side: "additions", start: 0, end: 5 },
+			{ kind: "line", id: "a", row: 3, line: 4, side: "additions", start: 0, end: 5 }
+		]);
+	});
+
+	it("finds matches in each of a file's paths", () => {
+		expect(findPathMatches("a", ["src/lib.rs", "crates/lib.rs"], "lib.rs", 100)).toEqual([
+			{ kind: "path", id: "a", path: "src/lib.rs", start: 4, end: 10 },
+			{ kind: "path", id: "a", path: "crates/lib.rs", start: 7, end: 13 }
 		]);
 	});
 });`
		]),
		changed("web/src/lib/components/lines/diff.ts", 28, 2, [
			7,
			` 	gap: boolean;
 }
 
-export interface DiffMatch {
+export interface DiffLineMatch {
+	kind: "line";
 	id: string;
 	row: number;
 	line: number;`,
			2,
			` 	end: number;
 }
 
+export interface DiffPathMatch {
+	kind: "path";
+	id: string;
+	path: string;
+	start: number;
+	end: number;
+}
+
+export type DiffMatch = DiffLineMatch | DiffPathMatch;
+
 const clean = (line: string | undefined): string => (line ?? "").replace(/\\r?\\n$/, "");
 
 const firstLine = (start: number, count: number): number => (count === 0 ? start + 1 : start);`,
			81,
			` 	rows: readonly DiffRow[],
 	query: string,
 	limit: number
-): DiffMatch[] => {
+): DiffLineMatch[] => {
 	const visible = rows.flatMap((row, index) => (row.gap ? [] : [{ row, index }]));
 	return findMatches(
 		visible.map(({ row }) => row.text),`,
			3,
			` 		const { row, index } = visible[match.line - 1];
 		const side = rowSide(row);
 		return {
+			kind: "line",
 			id,
 			row: index,
 			line: rowLine(row, side)!,`,
			3,
			` 		};
 	});
 };
+
+export const findPathMatches = (
+	id: string,
+	paths: readonly string[],
+	query: string,
+	limit: number
+): DiffPathMatch[] =>
+	findMatches(paths, query, limit).map((match) => ({
+		kind: "path",
+		id,
+		path: paths[match.line - 1],
+		start: match.start,
+		end: match.end
+	}));`
		]),
		changed("web/src/lib/components/repo/DiffCodeView.svelte", 23, 6, [
			37,
			` 		diffRows,
 		rowLine,
 		rowSide,
+		type DiffLineMatch,
 		type DiffMatch,
 		type DiffRow
 	} from "#lib/components/lines/diff.ts";`,
			515,
			` 				);
 	};
 
+	const pathElement = (key: string, path: string): HTMLElement | null => {
+		const header = headers.get(key)?.div;
+		if (!header) return null;
+		for (const element of header.querySelectorAll<HTMLElement>("[data-path]")) {
+			if (element.dataset.path === path) return element;
+		}
+		return null;
+	};
+
+	const matchElement = (match: DiffMatch): HTMLElement | null =>
+		match.kind === "path"
+			? pathElement(match.id, match.path)
+			: rowElement(match.id, rowsOf(match.id)?.[match.row], match.side);
+
 	const matchesById = $derived.by(() => {
 		const grouped: Record<string, { match: DiffMatch; index: number }[]> = {};
 		matches.forEach((match, index) => (grouped[match.id] ??= []).push({ match, index }));`,
			10,
			` 		const ranges: Range[] = [];
 		let active: Range | null = null;
 		for (const item of instance.getRenderedItems()) {
-			const rows = rowsOf(item.id);
-			if (!rows) continue;
 			for (const { match, index } of matchesById[item.id] ?? []) {
-				const row = rowElement(item.id, rows[match.row], match.side);
-				const range = row && textRange(row, match.start, match.end);
+				const element = matchElement(match);
+				const range = element && textRange(element, match.start, match.end);
 				if (!range) continue;
 				ranges.push(range);
 				if (index === current) active = range;`,
			18,
			` 		return box.top >= bounds.top && box.bottom <= bounds.bottom;
 	};
 
-	const matchTop = (match: DiffMatch): number | undefined => {
+	const matchTop = (match: DiffLineMatch): number | undefined => {
 		const top = view?.getTopForItem(match.id);
 		const rendered = view?.getRenderedItems().find((item) => item.id === match.id);
 		if (top == null || rendered?.type !== "diff" || !scroller) return undefined;`,
			8,
			` 	const nextFrame = () => new Promise((done) => requestAnimationFrame(done));
 
 	const revealMatch = async (match: DiffMatch) => {
+		if (match.kind === "path") {
+			if (!onScreen(matchElement(match))) scrollToFile(match.id);
+			return;
+		}
 		for (let attempt = 0; attempt < 4; attempt++) {
-			if (onScreen(rowElement(match.id, rowsOf(match.id)?.[match.row], match.side))) return;
+			if (onScreen(matchElement(match))) return;
 			const top = matchTop(match);
 			if (top !== undefined) {
 				scrollToOffset(top);`,
			34
		]),
		changed("web/src/lib/components/repo/DiffFileHeader.svelte", 2, 4, [
			36,
			` 		data-path={name}
 		class="flex min-w-0 flex-1 items-center overflow-hidden"
 	>
-		<span class="min-w-0 truncate">{cut === -1 ? name : name.slice(0, cut)}</span>
-		{#if cut !== -1}
-			<span class="shrink-0">{name.slice(cut)}</span>
-		{/if}
+		<span class="min-w-0 truncate">{cut === -1 ? name : name.slice(0, cut)}</span
+		>{#if cut !== -1}<span class="shrink-0">{name.slice(cut)}</span>{/if}
 	</span>
 {/snippet}
 `,
			35
		]),
		changed("web/src/lib/components/repo/DiffFiles.svelte", 12, 1, [
			13,
			` 	import type { DiffStyle } from "#lib/components/repo/pierre.ts";
 	import type { DiffEntry } from "#lib/components/repo/fileDiff.ts";
 	import { createDiffQueue } from "#lib/components/repo/diffQueue.ts";
-	import { diffRows, findDiffMatches, type DiffMatch } from "#lib/components/lines/diff.ts";
+	import {
+		diffRows,
+		findDiffMatches,
+		findPathMatches,
+		type DiffMatch
+	} from "#lib/components/lines/diff.ts";
 	import { MATCH_LIMIT } from "#lib/components/lines/search.ts";
 
 	interface Props {`,
			168,
			` 		const found: DiffMatch[] = [];
 		if (query === "") return found;
 		for (const file of diff.files) {
+			const paths =
+				file.oldName && file.oldName !== file.name
+					? [file.oldName, file.name]
+					: [file.name];
+			found.push(...findPathMatches(file.key, paths, query, MATCH_LIMIT - found.length));
+			if (found.length >= MATCH_LIMIT) break;
 			const parsed = entries.get(file.key);
 			if (!isOpen(file.key) || !parsed || !("hunks" in parsed)) continue;
 			found.push(`,
			37
		])
	];

	const mirror = {
		deps,
		diff: {
			stat: { insertions: 82, deletions: 17, files_changed: changes.length },
			contents: { oldRef: "46e0de66", newRef: "cfb83be6" },
			files: changes.map(({ name, insertions, deletions, lhs, rhs }, index) => ({
				key: `${name}→${name}`,
				name,
				kind: "changed" as const,
				stat: { insertions, deletions },
				lines: rhs.split("\n").length,
				sides: {
					lhs: side(name, (index * 2 + 1).toString(16).padStart(40, "0"), lhs),
					rhs: side(name, (index * 2 + 2).toString(16).padStart(40, "0"), rhs)
				}
			}))
		} satisfies RepoDiff
	};

	const pipeline: PipelineSummary = {
		id: "3n27fvpk2xa22",
		sha: commit.oid,
		createdAt: "2026-11-13T16:07:00Z",
		trigger: { kind: "push", targetRef: "master" },
		workflows: [
			{ name: "build.yml", status: "success", duration: 132_000 },
			{ name: "commit-lint.yml", status: "failed", duration: 25_000 },
			{ name: "fmt.yml", status: "success", duration: 24_000 },
			{ name: "lint.yml", status: "failed", duration: 61_000 },
			{ name: "test.yml", status: "success", duration: 108_000 },
			{ name: "web.yml", status: "success", duration: 94_000 }
		]
	};

	const subject = /^web\/components: match file names in the diff search/;

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "canvasElement">;

	const shadowText = (canvasElement: HTMLElement) =>
		[...canvasElement.querySelectorAll("diffs-container")]
			.map((host) => host.shadowRoot?.textContent ?? "")
			.join("\n");

	const fullCommit = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText(subject)).toBeVisible();
		await expect(canvas.getByText("Signed-off-by: eti <eti@eti.tf>")).toBeVisible();
		await expect(canvas.queryByText("Committer")).toBeNull();

		await expect(canvas.getByRole("button", { name: "Download commit" })).toBeVisible();

		// the filename is in the light-dom card header, the diff body in the
		// shadow root
		const fileName = await canvas.findByText("/diff.test.ts", {}, { timeout: 5000 });
		await expect(fileName).toBeVisible();
		await expect(fileName.parentElement).toHaveTextContent(
			/^web\/src\/lib\/components\/lines\s*\/diff\.test\.ts$/
		);
		await waitFor(() => expect(shadowText(canvasElement)).toContain("findPathMatches"), {
			timeout: 5000
		});
	};

	const hidesDownloadsForShortRef = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText(subject)).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Download commit" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitView",
		component: CommitView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			ref: commit.oid,
			commit: toMirrorCommitDetail(commit),
			parent: commit.parents[0] ?? "",
			changeId: mirrorChangeId(commit) ?? "",
			mirror,
			refNames: ["master"],
			pipelineStatuses: Promise.resolve({ [commit.oid]: pipeline })
		}
	});
</script>

<Story name="Full commit" play={fullCommit} />

<Story name="Split" args={{ diffStyle: "split" }} />

<Story name="Branch ref" args={{ ref: "master" }} play={hidesDownloadsForShortRef} />
