import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import * as ShTangledActorDefs from "../actor/defs.js";
import * as ShTangledMarkupMarkdown from "../markup/markdown.js";
import * as ShTangledRepoDefs from "../repo/defs.js";

const _patchViewSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.pull.defs#patchView"),
  ),
  base: /*#__PURE__*/ v.string(),
  createdAt: /*#__PURE__*/ v.datetimeString(),
  head: /*#__PURE__*/ v.string(),
});
const _pullViewSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.pull.defs#pullView"),
  ),
  get author() {
    return ShTangledActorDefs.profileViewBasicSchema;
  },
  cid: /*#__PURE__*/ v.cidString(),
  createdAt: /*#__PURE__*/ v.datetimeString(),
  get repo() {
    return ShTangledRepoDefs.repoViewBasicSchema;
  },
  state: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literalEnum(["closed", "merged", "open"]),
  ),
  targetBranch: /*#__PURE__*/ v.string(),
  title: /*#__PURE__*/ v.string(),
  uri: /*#__PURE__*/ v.resourceUriString(),
});
const _pullViewDetailedSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.pull.defs#pullViewDetailed"),
  ),
  get author() {
    return ShTangledActorDefs.profileViewBasicSchema;
  },
  get body() {
    return /*#__PURE__*/ v.optional(ShTangledMarkupMarkdown.mainSchema);
  },
  cid: /*#__PURE__*/ v.cidString(),
  createdAt: /*#__PURE__*/ v.datetimeString(),
  get repo() {
    return ShTangledRepoDefs.repoViewBasicSchema;
  },
  get source() {
    return /*#__PURE__*/ v.optional(sourceSchema);
  },
  state: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literalEnum(["closed", "merged", "open"]),
  ),
  targetBranch: /*#__PURE__*/ v.string(),
  title: /*#__PURE__*/ v.string(),
  uri: /*#__PURE__*/ v.resourceUriString(),
  /**
   * TODO: this should be paginated maybe even as a separate `listPatches` method
   */
  get versions() {
    return /*#__PURE__*/ v.array(patchViewSchema);
  },
});
const _sourceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.pull.defs#source"),
  ),
  branch: /*#__PURE__*/ v.string(),
  get repo() {
    return /*#__PURE__*/ v.optional(ShTangledRepoDefs.repoViewBasicSchema);
  },
});

type patchView$schematype = typeof _patchViewSchema;
type pullView$schematype = typeof _pullViewSchema;
type pullViewDetailed$schematype = typeof _pullViewDetailedSchema;
type source$schematype = typeof _sourceSchema;

export interface patchViewSchema extends patchView$schematype {}
export interface pullViewSchema extends pullView$schematype {}
export interface pullViewDetailedSchema extends pullViewDetailed$schematype {}
export interface sourceSchema extends source$schematype {}

export const patchViewSchema = _patchViewSchema as patchViewSchema;
export const pullViewSchema = _pullViewSchema as pullViewSchema;
export const pullViewDetailedSchema =
  _pullViewDetailedSchema as pullViewDetailedSchema;
export const sourceSchema = _sourceSchema as sourceSchema;

export interface PatchView extends v.InferInput<typeof patchViewSchema> {}
export interface PullView extends v.InferInput<typeof pullViewSchema> {}
export interface PullViewDetailed extends v.InferInput<
  typeof pullViewDetailedSchema
> {}
export interface Source extends v.InferInput<typeof sourceSchema> {}
