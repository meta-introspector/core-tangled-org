import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _mainSchema = /*#__PURE__*/ v.procedure("sh.tangled.repo.pull.merge", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * DID of the repository the pull lives on
       */
      repo: /*#__PURE__*/ v.didString(),
      /**
       * Record key of the pull to merge
       */
      rkey: /*#__PURE__*/ v.tidString(),
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * At-uris of the pulls this call marked merged, bottom of the stack first
       */
      merged: /*#__PURE__*/ v.array(/*#__PURE__*/ v.resourceUriString()),
      /**
       * Commit id the target branch ended on; the standing tip when the merge needed no move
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
    "sh.tangled.repo.pull.merge": mainSchema;
  }
}
