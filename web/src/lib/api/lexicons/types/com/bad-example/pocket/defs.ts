import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import * as OrgTangledTempActorDefs from "../../../org/tangled/temp/actor/defs.js";

const _preferencesSchema = /*#__PURE__*/ v.array(() => {
  return /*#__PURE__*/ v.variant([
    OrgTangledTempActorDefs.mentionHistoryPrefSchema,
    OrgTangledTempActorDefs.onboardingPrefSchema,
    OrgTangledTempActorDefs.privateKnotsPrefSchema,
    OrgTangledTempActorDefs.recentsPrefSchema,
    OrgTangledTempActorDefs.savedKnotPrefSchema,
    OrgTangledTempActorDefs.savedSpindlePrefSchema,
  ]);
});

type preferences$schematype = typeof _preferencesSchema;

export interface preferencesSchema extends preferences$schematype {}

export const preferencesSchema = _preferencesSchema as preferencesSchema;

export interface Preferences extends v.InferInput<typeof preferencesSchema> {}
