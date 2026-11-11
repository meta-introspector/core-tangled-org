import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _commitSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.temp2.getCommitStats#commit"),
  ),
  sha: /*#__PURE__*/ v.string(),
  /**
   * @maxLength 1000
   */
  subject: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
    /*#__PURE__*/ v.stringLength(0, 1000),
  ]),
});
const _mainSchema = /*#__PURE__*/ v.query(
  "sh.tangled.git.temp2.getCommitStats",
  {
    params: /*#__PURE__*/ v.object({
      /**
       * Actor whose commits to count.
       */
      actor: /*#__PURE__*/ v.didString(),
      /**
       * @minimum 1
       * @maximum 24
       * @default 7
       */
      months: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
          /*#__PURE__*/ v.integerRange(1, 24),
        ]),
        7,
      ),
    }),
    output: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        /**
         * @maxLength 24
         */
        get months() {
          return /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.array(monthSchema), [
            /*#__PURE__*/ v.arrayLength(0, 24),
          ]);
        },
      }),
    },
  },
);
const _monthSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.temp2.getCommitStats#month"),
  ),
  /**
   * Commits attributed to the actor during this month.
   * @minimum 0
   */
  commits: /*#__PURE__*/ v.integer(),
  /**
   * Repos the actor committed to during this month.
   * @minimum 0
   */
  repoCount: /*#__PURE__*/ v.integer(),
  /**
   * The ten repos the actor committed to most this month, busiest first.
   * @maxLength 10
   */
  get repos() {
    return /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.array(repoCommitsSchema), [
      /*#__PURE__*/ v.arrayLength(0, 10),
    ]);
  },
  /**
   * Start of this UTC calendar month.
   */
  start: /*#__PURE__*/ v.datetimeString(),
});
const _repoCommitsSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.temp2.getCommitStats#repoCommits"),
  ),
  /**
   * @minimum 0
   */
  commits: /*#__PURE__*/ v.integer(),
  /**
   * Most recent commits in this repo during the month.
   */
  get recent() {
    return /*#__PURE__*/ v.array(commitSchema);
  },
  /**
   * DID of the repo the commits were first seen in.
   */
  repo: /*#__PURE__*/ v.didString(),
});

type commit$schematype = typeof _commitSchema;
type main$schematype = typeof _mainSchema;
type month$schematype = typeof _monthSchema;
type repoCommits$schematype = typeof _repoCommitsSchema;

export interface commitSchema extends commit$schematype {}
export interface mainSchema extends main$schematype {}
export interface monthSchema extends month$schematype {}
export interface repoCommitsSchema extends repoCommits$schematype {}

export const commitSchema = _commitSchema as commitSchema;
export const mainSchema = _mainSchema as mainSchema;
export const monthSchema = _monthSchema as monthSchema;
export const repoCommitsSchema = _repoCommitsSchema as repoCommitsSchema;

export interface Commit extends v.InferInput<typeof commitSchema> {}
export interface Month extends v.InferInput<typeof monthSchema> {}
export interface RepoCommits extends v.InferInput<typeof repoCommitsSchema> {}

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "sh.tangled.git.temp2.getCommitStats": mainSchema;
  }
}
