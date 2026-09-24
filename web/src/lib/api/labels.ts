import type { Datetime, Nsid, ResourceUri } from "@atcute/lexicons/syntax";
import { now as tidNow } from "@atcute/tid";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
import { createBobbinClient, type BobbinContext, type XrpcRequestInit } from "$lib/api/client";
import type * as ShTangledLabelDefinition from "$lib/api/lexicons/types/sh/tangled/label/definition";
import { collect } from "$lib/api/pagination";
import type { RecordView, RepoRecord } from "$lib/api/records";
import { saveRepoRecord } from "$lib/api/repoSettings";
import { createRecord, deleteRecord, type WrittenRecord } from "$lib/api/write";
import { rkeyFromUri } from "$lib/api/uri";

export type LabelDefinition = ShTangledLabelDefinition.Main;

const LABEL_DEFINITION_COLLECTION = "sh.tangled.label.definition" as Nsid;
const ISSUE_SCOPE = "sh.tangled.repo.issue" as Nsid;
const PULL_SCOPE = "sh.tangled.repo.pull" as Nsid;

export const DEFAULT_LABEL_OWNER = "did:plc:wshs7t2adsemcrrd4snkeqli";
export const DEFAULT_LABELS = [
	`at://${DEFAULT_LABEL_OWNER}/sh.tangled.label.definition/wontfix`,
	`at://${DEFAULT_LABEL_OWNER}/sh.tangled.label.definition/good-first-issue`,
	`at://${DEFAULT_LABEL_OWNER}/sh.tangled.label.definition/duplicate`,
	`at://${DEFAULT_LABEL_OWNER}/sh.tangled.label.definition/documentation`,
	`at://${DEFAULT_LABEL_OWNER}/sh.tangled.label.definition/assignee`
] as ResourceUri[];

export interface LabelView {
	uri: string;
	value: LabelDefinition;
}

export const listLabelDefinitions = async (
	ctx: BobbinContext,
	subject: string,
	init?: XrpcRequestInit
): Promise<LabelView[]> => {
	const items = await collect(
		ctx,
		"sh.tangled.label.listDefinitions",
		{ subject, limit: 100 },
		{ ...init, maxPages: 5 }
	);
	return items.map((item) => ({ uri: item.uri, value: item.value as LabelDefinition }));
};

export const isBasicLabel = (label: LabelDefinition): boolean => label.valueType.type === "null";

export interface CustomLabelInput {
	name: string;
	color: string;
	issues: boolean;
	pulls: boolean;
	keyValue: boolean;
}

export const createRepoLabel = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RecordView<RepoRecord>,
	input: CustomLabelInput
): Promise<LabelView> => {
	const value: LabelDefinition = {
		$type: "sh.tangled.label.definition",
		name: input.name,
		color: input.color,
		scope: [...(input.issues ? [ISSUE_SCOPE] : []), ...(input.pulls ? [PULL_SCOPE] : [])],
		valueType: input.keyValue
			? { type: "string", format: "any" }
			: { type: "null", format: "any" },
		createdAt: new Date().toISOString() as Datetime
	};
	const written = await createRecord<LabelDefinition>(
		agent,
		LABEL_DEFINITION_COLLECTION,
		value,
		tidNow()
	);
	await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: bobbinUrl }), written);
	try {
		await saveRepoRecord(agent, bobbinUrl, repo, {
			labels: [...(repo.value.labels ?? []), written.uri]
		});
	} catch (cause) {
		// roll back the orphaned definition; an unsubscribed label is invisible
		await deleteLabelDefinition(agent, written.uri).catch(() => {});
		throw cause;
	}
	return { uri: written.uri, value };
};

export const deleteLabelDefinition = (agent: OAuthUserAgent, uri: string): Promise<void> =>
	deleteRecord(agent, LABEL_DEFINITION_COLLECTION, rkeyFromUri(uri));

export const deleteRepoLabel = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	repo: RecordView<RepoRecord>,
	uri: string
): Promise<void> => {
	const labels: readonly string[] = repo.value.labels ?? [];
	if (labels.includes(uri)) {
		await saveRepoRecord(agent, bobbinUrl, repo, {
			labels: labels.filter((candidate) => candidate !== uri)
		});
	}
	await deleteLabelDefinition(agent, uri);
	await awaitDeletedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), uri as ResourceUri);
};
