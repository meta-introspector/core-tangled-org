import type { Datetime, Did, Nsid, ResourceUri } from "@atcute/lexicons/syntax";
import { now as tidNow } from "@atcute/tid";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
import { createBobbinClient, type BobbinContext, type XrpcRequestInit } from "$lib/api/client";
import type * as OrgTangledLabelDefinition from "$lib/api/lexicons/types/org/tangled/label/definition";
import type * as OrgTangledLabelDefs from "$lib/api/lexicons/types/org/tangled/label/defs";
import type * as ShTangledLabelDefinition from "$lib/api/lexicons/types/sh/tangled/label/definition";
import type * as ShTangledLabelOp from "$lib/api/lexicons/types/sh/tangled/label/op";
import { collect } from "$lib/api/pagination";
import { createRecord, deleteRecord, type WrittenRecord } from "$lib/api/write";
import { rkeyFromUri } from "$lib/api/uri";

export type LabelDefinition = OrgTangledLabelDefinition.Main;
export type LabelToken = OrgTangledLabelDefs.LabelToken;
// TODO: drop once label writes move to the repo authority
type LegacyLabelDefinition = ShTangledLabelDefinition.Main;
export type LabelOp = ShTangledLabelOp.Main;
export type LabelOperand = ShTangledLabelOp.Operand;

const LABEL_DEFINITION_COLLECTION = "sh.tangled.label.definition" as Nsid;
const LABEL_DEFINITION_NSID = "org.tangled.label.definition";
const LABEL_OP_COLLECTION = "sh.tangled.label.op" as Nsid;
const ISSUE_SCOPE = "sh.tangled.repo.issue" as Nsid;
const PULL_SCOPE = "sh.tangled.repo.pull" as Nsid;

export const BASIC_LABEL_VALUE = "null";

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
	repoDid: string,
	init?: XrpcRequestInit
): Promise<LabelView[]> => {
	const items = await collect(
		ctx,
		"sh.tangled.label.listDefinitions",
		{ subject: repoDid as Did, limit: 100 },
		{ ...init, maxPages: 5 }
	);
	return items.map((item) => ({ uri: item.uri, value: item.value as LabelDefinition }));
};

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
	input: CustomLabelInput
): Promise<LabelView> => {
	// TODO: create label under repository's authority
	const value: LegacyLabelDefinition = {
		$type: "sh.tangled.label.definition",
		name: input.name,
		color: input.color,
		scope: [...(input.issues ? [ISSUE_SCOPE] : []), ...(input.pulls ? [PULL_SCOPE] : [])],
		valueType: input.keyValue
			? { type: "string", format: "any" }
			: { type: "null", format: "any" },
		createdAt: new Date().toISOString() as Datetime
	};
	const written = await createRecord<LegacyLabelDefinition>(
		agent,
		LABEL_DEFINITION_COLLECTION,
		value,
		tidNow()
	);
	await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: bobbinUrl }), written);
	return {
		uri: written.uri,
		value: {
			$type: LABEL_DEFINITION_NSID,
			name: value.name,
			color: value.color,
			createdAt: value.createdAt
		}
	};
};

export const deleteLabelDefinition = (agent: OAuthUserAgent, uri: string): Promise<void> =>
	deleteRecord(agent, LABEL_DEFINITION_COLLECTION, rkeyFromUri(uri));

export const deleteRepoLabel = async (
	agent: OAuthUserAgent,
	bobbinUrl: string,
	uri: string
): Promise<void> => {
	await deleteLabelDefinition(agent, uri);
	await awaitDeletedRecord(createBobbinClient({ serviceUrl: bobbinUrl }), uri as ResourceUri);
};

export type AppliedLabels = Record<string, string[]>;

export interface SubjectLabels {
	definitions: LabelView[];
	applied: AppliedLabels;
}

export const NO_SUBJECT_LABELS: SubjectLabels = { definitions: [], applied: {} };

export const labelDefinitionUri = (repoDid: string, key: string): string =>
	`at://${repoDid}/${LABEL_DEFINITION_NSID}/${key}`;

export const loadSubjectLabels = async (
	ctx: BobbinContext,
	repoDid: string,
	tokens: readonly LabelToken[],
	init?: XrpcRequestInit
): Promise<SubjectLabels> => ({
	definitions: await listLabelDefinitions(ctx, repoDid, init),
	applied: Object.fromEntries(
		tokens.map((token) => [labelDefinitionUri(repoDid, token.key), [BASIC_LABEL_VALUE]])
	)
});

export const createLabelOp = (
	agent: OAuthUserAgent,
	subject: string,
	change: { add: LabelOperand[]; delete: LabelOperand[] }
): Promise<WrittenRecord> =>
	createRecord<LabelOp>(
		agent,
		LABEL_OP_COLLECTION,
		{
			$type: "sh.tangled.label.op",
			subject: subject as ResourceUri,
			add: change.add,
			delete: change.delete,
			performedAt: new Date().toISOString() as Datetime
		},
		tidNow()
	);
