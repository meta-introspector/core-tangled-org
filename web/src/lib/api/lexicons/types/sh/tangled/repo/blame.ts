import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _authorSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.repo.blame#author"),
  ),
  email: /*#__PURE__*/ v.string(),
  name: /*#__PURE__*/ v.string(),
});
const _commitSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.repo.blame#commit"),
  ),
  get author() {
    return authorSchema;
  },
  /**
   * Git author timestamp
   */
  authoredAt: /*#__PURE__*/ v.datetimeString(),
  sha: /*#__PURE__*/ v.string(),
  subject: /*#__PURE__*/ v.string(),
});
const _mainSchema = /*#__PURE__*/ v.query("sh.tangled.repo.blame", {
  params: /*#__PURE__*/ v.object({
    /**
     * Path to the file within the repository
     */
    path: /*#__PURE__*/ v.string(),
    /**
     * Git reference (branch, tag, or commit SHA)
     */
    ref: /*#__PURE__*/ v.string(),
    /**
     * AT-URI of the sh.tangled.repo record
     */
    repo: /*#__PURE__*/ v.resourceUriString(),
  }),
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * The resolved git commit object ID
       */
      commit: /*#__PURE__*/ v.string(),
      /**
       * Unique commits referenced by blame runs
       */
      get commits() {
        return /*#__PURE__*/ v.array(commitSchema);
      },
      /**
       * Complete, gap-free one-based line ranges sorted by start
       */
      get runs() {
        return /*#__PURE__*/ v.array(runSchema);
      },
    }),
  },
});
const _runSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.repo.blame#run"),
  ),
  /**
   * SHA of the commit in the output commits array
   */
  commit: /*#__PURE__*/ v.string(),
  /**
   * Number of consecutive lines in this run
   * @minimum 1
   */
  count: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
    /*#__PURE__*/ v.integerRange(1),
  ]),
  /**
   * First one-based line in this run
   * @minimum 1
   */
  start: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
    /*#__PURE__*/ v.integerRange(1),
  ]),
});

type author$schematype = typeof _authorSchema;
type commit$schematype = typeof _commitSchema;
type main$schematype = typeof _mainSchema;
type run$schematype = typeof _runSchema;

export interface authorSchema extends author$schematype {}
export interface commitSchema extends commit$schematype {}
export interface mainSchema extends main$schematype {}
export interface runSchema extends run$schematype {}

export const authorSchema = _authorSchema as authorSchema;
export const commitSchema = _commitSchema as commitSchema;
export const mainSchema = _mainSchema as mainSchema;
export const runSchema = _runSchema as runSchema;

export interface Author extends v.InferInput<typeof authorSchema> {}
export interface Commit extends v.InferInput<typeof commitSchema> {}
export interface Run extends v.InferInput<typeof runSchema> {}

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "sh.tangled.repo.blame": mainSchema;
  }
}
