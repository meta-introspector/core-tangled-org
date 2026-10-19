import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _conflictSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.git.mergeCheck#conflict"),
  ),
  /**
   * Path of the conflicted file
   */
  filename: /*#__PURE__*/ v.string(),
  /**
   * Why the file conflicts
   */
  reason: /*#__PURE__*/ v.string(),
});
const _mainSchema = /*#__PURE__*/ v.procedure("org.tangled.git.mergeCheck", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Target branch. Defaults to the ticket's targetBranch, falling back to the repo's default branch.
       */
      branch: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      /**
       * Record key of the org.tangled.review.patch record to check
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
      get conflicts() {
        return /*#__PURE__*/ v.array(conflictSchema);
      },
      /**
       * Whether the merge has unresolved conflicts
       */
      isConflicted: /*#__PURE__*/ v.boolean(),
      /**
       * Additional detail, e.g. unrelated histories
       */
      message: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
    }),
  },
});

type conflict$schematype = typeof _conflictSchema;
type main$schematype = typeof _mainSchema;

export interface conflictSchema extends conflict$schematype {}
export interface mainSchema extends main$schematype {}

export const conflictSchema = _conflictSchema as conflictSchema;
export const mainSchema = _mainSchema as mainSchema;

export interface Conflict extends v.InferInput<typeof conflictSchema> {}

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "org.tangled.git.mergeCheck": mainSchema;
  }
}
