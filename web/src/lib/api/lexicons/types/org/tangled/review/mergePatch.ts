import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _mainSchema = /*#__PURE__*/ v.procedure("org.tangled.review.mergePatch", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Record key of the org.tangled.review.patch record to merge
       */
      patch: /*#__PURE__*/ v.cidString(),
      /**
       * DID of the repository
       */
      repo: /*#__PURE__*/ v.didString(),
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Patch records merged by this call
       */
      merged: /*#__PURE__*/ v.array(/*#__PURE__*/ v.resourceUriString()),
      /**
       * Commit Object ID the target branch ended on; the current tip when no move was needed
       */
      tip: /*#__PURE__*/ v.string(),
    }),
  },
});

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "org.tangled.review.mergePatch": mainSchema;
  }
}
