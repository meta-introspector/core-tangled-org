import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";

const _externalSourceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.workflow#externalSource"),
  ),
  link: /*#__PURE__*/ v.genericUriString(),
  /**
   * human-readable name of external source
   */
  name: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
});
const _fileSourceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.workflow#fileSource"),
  ),
  /**
   * @minLength 40
   * @maxLength 128
   */
  commit: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
    /*#__PURE__*/ v.stringLength(40, 128),
  ]),
  get lines() {
    return /*#__PURE__*/ v.optional(lineRangeSchema);
  },
  /**
   * @minLength 1
   */
  path: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
    /*#__PURE__*/ v.stringLength(1),
  ]),
  repo: /*#__PURE__*/ v.didString(),
});
const _lineRangeSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.workflow#lineRange"),
  ),
  /**
   * @minimum 1
   */
  end: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
    /*#__PURE__*/ v.integerRange(1),
  ]),
  /**
   * @minimum 1
   */
  start: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
    /*#__PURE__*/ v.integerRange(1),
  ]),
});
const _mainSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.workflow"),
  ),
  /**
   * Fingerprint of the workflow definition as resolved by the spindle.
   */
  hash: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
  /**
   * @minLength 1
   * @maxLength 128
   */
  id: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
    /*#__PURE__*/ v.stringLength(1, 128),
  ]),
  /**
   * Human-readable name of the workflow
   * @minLength 1
   * @maxLength 128
   */
  name: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
      /*#__PURE__*/ v.stringLength(1, 128),
    ]),
  ),
  get source() {
    return /*#__PURE__*/ v.variant([externalSourceSchema, fileSourceSchema]);
  },
  /**
   * Event types that triggers this workflow.
   */
  triggers: /*#__PURE__*/ v.array(
    /*#__PURE__*/ v.string<
      | "org.tangled.ci.trigger.manual"
      | "org.tangled.ci.trigger.schedule"
      | "org.tangled.event.pullRequest"
      | "org.tangled.event.push"
      | (string & {})
    >(),
  ),
});

type externalSource$schematype = typeof _externalSourceSchema;
type fileSource$schematype = typeof _fileSourceSchema;
type lineRange$schematype = typeof _lineRangeSchema;
type main$schematype = typeof _mainSchema;

export interface externalSourceSchema extends externalSource$schematype {}
export interface fileSourceSchema extends fileSource$schematype {}
export interface lineRangeSchema extends lineRange$schematype {}
export interface mainSchema extends main$schematype {}

export const externalSourceSchema =
  _externalSourceSchema as externalSourceSchema;
export const fileSourceSchema = _fileSourceSchema as fileSourceSchema;
export const lineRangeSchema = _lineRangeSchema as lineRangeSchema;
export const mainSchema = _mainSchema as mainSchema;

export interface ExternalSource extends v.InferInput<
  typeof externalSourceSchema
> {}
export interface FileSource extends v.InferInput<typeof fileSourceSchema> {}
export interface LineRange extends v.InferInput<typeof lineRangeSchema> {}
export interface Main extends v.InferInput<typeof mainSchema> {}
