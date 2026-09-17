import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as ShTangledGitDefs from "../defs.js";

const _commitSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.temp2.listCommits#commit"),
  ),
  get author() {
    return ShTangledGitDefs.signatureSchema;
  },
  get committer() {
    return ShTangledGitDefs.signatureSchema;
  },
  get extraHeaders() {
    return /*#__PURE__*/ v.array(headerSchema);
  },
  message: /*#__PURE__*/ v.string(),
  oid: /*#__PURE__*/ v.string(),
  parents: /*#__PURE__*/ v.array(/*#__PURE__*/ v.string()),
  get stat() {
    return /*#__PURE__*/ v.optional(ShTangledGitDefs.diffStatSchema);
  },
  tree: /*#__PURE__*/ v.string(),
});
const _headerSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.temp2.listCommits#header"),
  ),
  key: /*#__PURE__*/ v.string(),
  value: /*#__PURE__*/ v.string(),
});
const _mainSchema = /*#__PURE__*/ v.query("sh.tangled.git.temp2.listCommits", {
  params: /*#__PURE__*/ v.object({
    after: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
    /**
     * @default false
     */
    allRefs: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.boolean(), false),
    before: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
    /**
     * Diff each commit against its first parent and include a line stat
     * @default false
     */
    includeStats: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.boolean(), false),
    /**
     * Maximum number of commits to return
     * @minimum 1
     * @maximum 100
     * @default 50
     */
    limit: /*#__PURE__*/ v.optional(
      /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
        /*#__PURE__*/ v.integerRange(1, 100),
      ]),
      50,
    ),
    ranges: /*#__PURE__*/ v.optional(
      /*#__PURE__*/ v.array(/*#__PURE__*/ v.string()),
    ),
    /**
     * DID of the repository
     */
    repo: /*#__PURE__*/ v.didString(),
    /**
     * Number of matching commits to skip. A poor man's pagination.
     * @minimum 0
     * @default 0
     */
    skip: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.integer(), 0),
  }),
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      get commits() {
        return /*#__PURE__*/ v.array(commitSchema);
      },
    }),
  },
});

type commit$schematype = typeof _commitSchema;
type header$schematype = typeof _headerSchema;
type main$schematype = typeof _mainSchema;

export interface commitSchema extends commit$schematype {}
export interface headerSchema extends header$schematype {}
export interface mainSchema extends main$schematype {}

export const commitSchema = _commitSchema as commitSchema;
export const headerSchema = _headerSchema as headerSchema;
export const mainSchema = _mainSchema as mainSchema;

export interface Commit extends v.InferInput<typeof commitSchema> {}
export interface Header extends v.InferInput<typeof headerSchema> {}

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "sh.tangled.git.temp2.listCommits": mainSchema;
  }
}
