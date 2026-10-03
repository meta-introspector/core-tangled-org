import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as OrgTangledGitOid from "../git/oid.js";

const _mainSchema = /*#__PURE__*/ v.record(
  /*#__PURE__*/ v.string(),
  /*#__PURE__*/ v.object({
    $type: /*#__PURE__*/ v.literal("org.tangled.review.patch"),
    get base() {
      return OrgTangledGitOid.mainSchema;
    },
    createdAt: /*#__PURE__*/ v.datetimeString(),
    get head() {
      return OrgTangledGitOid.mainSchema;
    },
    /**
     * ticket-id
     */
    ticket: /*#__PURE__*/ v.recordKeyString(),
  }),
);

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface Main extends v.InferInput<typeof mainSchema> {}

declare module "@atcute/lexicons/ambient" {
  interface Records {
    "org.tangled.review.patch": mainSchema;
  }
}
