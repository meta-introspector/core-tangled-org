import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _conflictInfoSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.mergeCheck#conflictInfo"),
  ),
  /**
   * Name of the conflicted file
   */
  filename: /*#__PURE__*/ v.string(),
  /**
   * Reason for the conflict
   */
  reason: /*#__PURE__*/ v.string(),
});
const _mainSchema = /*#__PURE__*/ v.procedure("sh.tangled.git.mergeCheck", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Target branch to merge into
       */
      branch: /*#__PURE__*/ v.string(),
      /**
       * DID of Git repository
       */
      repo: /*#__PURE__*/ v.didString(),
      get source() {
        return sourceSchema;
      },
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * List of files with merge conflicts
       */
      get conflicts() {
        return /*#__PURE__*/ v.optional(
          /*#__PURE__*/ v.array(conflictInfoSchema),
        );
      },
      /**
       * Whether the merge has conflicts
       */
      isConflicted: /*#__PURE__*/ v.boolean(),
      /**
       * Additional message about the merge check
       */
      message: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
    }),
  },
});
const _sourceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.mergeCheck#source"),
  ),
  /**
   * Head commit ID of PR to merge
   */
  commit: /*#__PURE__*/ v.string(),
  /**
   * DID of source git repository
   */
  repo: /*#__PURE__*/ v.didString(),
});

type conflictInfo$schematype = typeof _conflictInfoSchema;
type main$schematype = typeof _mainSchema;
type source$schematype = typeof _sourceSchema;

export interface conflictInfoSchema extends conflictInfo$schematype {}
export interface mainSchema extends main$schematype {}
export interface sourceSchema extends source$schematype {}

export const conflictInfoSchema = _conflictInfoSchema as conflictInfoSchema;
export const mainSchema = _mainSchema as mainSchema;
export const sourceSchema = _sourceSchema as sourceSchema;

export interface ConflictInfo extends v.InferInput<typeof conflictInfoSchema> {}
export interface Source extends v.InferInput<typeof sourceSchema> {}

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "sh.tangled.git.mergeCheck": mainSchema;
  }
}
