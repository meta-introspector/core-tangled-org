import { ClientResponseError } from "@atcute/client";
import { repoAccessErrorMessage } from "#lib/api/load.ts";
import type * as CiDefs from "#lib/api/lexicons/types/org/tangled/ci/defs.ts";

export const MANUAL_TRIGGER = "org.tangled.ci.trigger.manual";

const INPUT_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const MAX_INPUT_NAME = 64;

export interface CustomInput {
	id: number;
	key: string;
	value: string;
}

export const envName = (name: string) => `TANGLED_INPUT_${name.toUpperCase()}`;

export const inputKeyId = (prefix: string, row: number) => `${prefix}-key-${row}`;

export const isManual = (workflow: CiDefs.Workflow) => workflow.triggers.includes(MANUAL_TRIGGER);

export const commitOf = (workflows: readonly CiDefs.Workflow[]): string | undefined => {
	for (const workflow of workflows) {
		const source = workflow.source;
		if (source.$type === "org.tangled.ci.defs#fileSource") return source.commit;
	}
	return undefined;
};

export const suggestName = (name: string): string => {
	const cleaned = name.trim().replace(/[^A-Za-z0-9_]+/g, "_");
	return /^[0-9]/.test(cleaned) ? `_${cleaned}` : cleaned;
};

export const inputError = (row: CustomInput, rows: readonly CustomInput[]): string | undefined => {
	const key = row.key.trim();
	if (key === "") return row.value === "" ? undefined : "Add a name for this value";
	if (key.length > MAX_INPUT_NAME) return `Keep names under ${MAX_INPUT_NAME} characters`;
	if (!INPUT_NAME.test(key)) {
		const suggestion = suggestName(key);
		return INPUT_NAME.test(suggestion)
			? `Use letters, digits and underscores, like ${suggestion}`
			: "Use letters, digits and underscores";
	}
	const first = rows.find((other) => other.key.trim().toUpperCase() === key.toUpperCase());
	if (first && first.id !== row.id) return "Same name as another input";
	return undefined;
};

export const triggerInputs = (rows: readonly CustomInput[]): { key: string; value: string }[] =>
	rows.flatMap((row) =>
		row.key.trim() === "" ? [] : [{ key: row.key.trim(), value: row.value }]
	);

export const shortSha = (sha: string) => sha.slice(0, 7);

export interface Problem {
	message: string;
	details?: string;
	stale?: boolean;
}

export const runError = (cause: unknown, branch: string): Problem => {
	const accessMessage = repoAccessErrorMessage(cause);
	if (accessMessage) return { message: accessMessage };
	if (!(cause instanceof ClientResponseError))
		return { message: cause instanceof Error ? cause.message : "Couldn't reach the spindle" };
	const message = cause.description ?? "";
	switch (cause.error) {
		case "AccessControl":
		case "Auth":
			return { message: "You need push access to run workflows here" };
		case "OwnerPaused":
			return { message: "Pipelines are paused for this repository's owner" };
		case "RepoNotFound":
			return { message: "The spindle hasn't indexed this repository yet" };
		case "Busy":
			return { message: "The spindle is busy, try again in a moment" };
		case "InvalidRequest":
			if (/no workflows to run/.test(message))
				return { message: "None of the selected workflows can run on this commit" };
			return { message: "The spindle refused this run", details: message || undefined };
	}
	if (/does not contain commit/.test(message))
		return { message: `${branch} moved while this was open`, stale: true };
	return { message: "The spindle couldn't start this run", details: message || undefined };
};

export const definitionsError = (cause: unknown, branch: string): Problem => {
	if (!(cause instanceof ClientResponseError)) return { message: "Couldn't reach the spindle" };
	const message = cause.description ?? "";
	switch (cause.error) {
		case "RefNotFound":
			return { message: `${branch} no longer exists` };
		case "RepoNotFound":
			return { message: "The spindle hasn't indexed this repository yet" };
	}
	if (cause.status === 429)
		return { message: "The spindle is busy reading workflows, try again in a moment" };
	const parsing = message.match(/parsing workflow (\S+?):/);
	if (parsing)
		return { message: `${parsing[1]} on ${branch} isn't a valid workflow`, details: message };
	return { message: `Couldn't read the workflows on ${branch}`, details: message || undefined };
};
