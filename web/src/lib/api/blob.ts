import { error } from "@sveltejs/kit";
import { ClientResponseError } from "$lib/api/client";
import { blob as gitBlob, gitTarget } from "$lib/api/gitclient";
import { toHttpError } from "$lib/api/load";
import { toTreeCommitSummary, type CommitSummary } from "$lib/api/repo";
import { isMarkdownFile } from "$lib/markup";
import { renderReadme, type RepoLoadEvent, type RepoParent } from "./repoIndex";

export type BlobKind = "code" | "markup" | "svg" | "image" | "video" | "submodule" | "other";

export type BlobViewMode = "code" | "rendered";

export interface RepoBlobView {
	ref: string;
	path: string;
	kind: BlobKind;
	sizeLabel: string | null;
	lines: number | null;
	contents: string | null;
	renderedHtml: string | null;
	fileTooLarge: boolean;
	defaultView: BlobViewMode;
	submodule: { name: string; url: string } | null;
	lastCommit: CommitSummary | null;
}

// this uses the same 1MiB inline cap as the appview's maxBlobSize.
export const MAX_INLINE_SIZE = 1 << 20;

// go-humanize's Bytes
export const formatBytes = (bytes: number): string => {
	if (bytes < 1000) return `${bytes} B`;
	const units = ["kB", "MB", "GB", "TB", "PB", "EB"];
	let value = bytes;
	let unit = "B";
	for (const next of units) {
		if (value < 1000) break;
		value /= 1000;
		unit = next;
	}
	let rendered = value < 10 ? value.toFixed(1) : String(Math.round(value));
	// rounding can push the value up to 1000 in the current unit, for example "1000 kB". When
	// this happens, the code moves to the next unit and formats the value again, for example
	// "1.0 MB".
	if (Number.parseFloat(rendered) >= 1000 && unit !== "EB") {
		value /= 1000;
		unit = units[units.indexOf(unit) + 1];
		rendered = value < 10 ? value.toFixed(1) : String(Math.round(value));
	}
	return `${rendered} ${unit}`;
};

// some application/* types are textual, for example json and toml. These get isBinary=false,
// although their MIME type is not text/*.
export const classifyBlob = (blob: {
	path: string;
	mimeType?: string;
	isBinary?: boolean;
	submodule?: unknown;
}): BlobKind => {
	if (blob.submodule) return "submodule";
	const mediaType = (blob.mimeType ?? "").split(";")[0].trim().toLowerCase();
	if (mediaType === "image/svg+xml") return "svg";
	if (mediaType.startsWith("image/")) return "image";
	if (mediaType.startsWith("video/")) return "video";
	if (blob.isBinary === false || mediaType.startsWith("text/")) {
		return isMarkdownFile(blob.path) ? "markup" : "code";
	}
	return "other";
};

export const hasTextView = (kind: BlobKind): boolean =>
	kind === "code" || kind === "markup" || kind === "svg";

export const hasRenderedView = (kind: BlobKind): boolean => kind === "markup" || kind === "svg";

// a trailing newline stops the last line. It does not start a new line.
const countLines = (text: string): number => {
	if (text === "") return 0;
	const lines = text.split("\n").length;
	return text.endsWith("\n") ? lines - 1 : lines;
};

export const loadRepoBlob = async (
	event: RepoLoadEvent,
	parent: RepoParent,
	ref: string,
	path: string
): Promise<RepoBlobView> => {
	const git = gitTarget(parent.publicConfig, parent.repo, event.fetch);

	// the knot returns 404 for a directory and for a missing path in the same way. When
	// knot2's repo_blob is larger than its serving limit, it returns 413 instead of size json
	// data (knot-xrpc reads.rs).
	const output = await gitBlob(git, { ref, path }, MAX_INLINE_SIZE).catch(
		(cause: unknown): Awaited<ReturnType<typeof gitBlob>> | null => {
			if (cause instanceof ClientResponseError && cause.status === 404) {
				error(404, `${path} does not exist at ${ref}`);
			}
			if (
				cause instanceof ClientResponseError &&
				(cause.status === 413 || cause.error === "BlobTooLarge")
			) {
				return null;
			}
			return toHttpError(cause, "Could not load file");
		}
	);

	if (output === null) {
		return {
			ref,
			path,
			kind: "other",
			sizeLabel: null,
			lines: null,
			contents: null,
			renderedHtml: null,
			fileTooLarge: true,
			defaultView: "code",
			submodule: null,
			lastCommit: null
		};
	}

	const kind = classifyBlob(output);
	const size = output.size ?? null;
	const fileTooLarge =
		output.fileTooLarge === true ||
		(hasTextView(kind) && size !== null && size > MAX_INLINE_SIZE);

	const contents =
		hasTextView(kind) && !fileTooLarge && output.encoding === "utf-8"
			? (output.content ?? null)
			: null;

	const renderedHtml =
		kind === "markup" && contents !== null
			? await renderReadme(
					{ filename: path, contents },
					parent,
					event,
					ref,
					path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : undefined
				)
			: null;

	// renderReadme returns null if the content is larger than its source limit. In that case,
	// the view uses the code kind instead of markup.
	const viewKind = kind === "markup" && renderedHtml === null ? "code" : kind;

	const lastCommit = output.lastCommit
		? toTreeCommitSummary({
				hash: output.lastCommit.hash,
				message: output.lastCommit.message,
				when: output.lastCommit.when,
				author: output.lastCommit.author
			})
		: null;

	return {
		ref,
		path,
		kind: viewKind,
		sizeLabel: size === null ? null : formatBytes(size),
		lines: contents !== null ? countLines(contents) : null,
		contents,
		renderedHtml,
		fileTooLarge,
		defaultView: hasRenderedView(viewKind)
			? event.url.searchParams.has("code")
				? "code"
				: "rendered"
			: "code",
		submodule: output.submodule
			? { name: output.submodule.name, url: output.submodule.url }
			: null,
		lastCommit
	};
};
