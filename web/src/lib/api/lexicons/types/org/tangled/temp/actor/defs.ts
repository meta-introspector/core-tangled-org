import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";

const _onboardingPrefSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.temp.actor.defs#onboardingPref"),
  ),
  completedAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
  nudgeDismissedAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
  startedAt: /*#__PURE__*/ v.datetimeString(),
});
const _savedKnotPrefSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.temp.actor.defs#savedKnotPref"),
  ),
  get items() {
    return /*#__PURE__*/ v.array(savedServiceSchema);
  },
});
const _savedServiceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.temp.actor.defs#savedService"),
  ),
  id: /*#__PURE__*/ v.string(),
  value: /*#__PURE__*/ v.string(),
});
const _savedSpindlePrefSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.temp.actor.defs#savedSpindlePref"),
  ),
  get items() {
    return /*#__PURE__*/ v.array(savedServiceSchema);
  },
});

type onboardingPref$schematype = typeof _onboardingPrefSchema;
type savedKnotPref$schematype = typeof _savedKnotPrefSchema;
type savedService$schematype = typeof _savedServiceSchema;
type savedSpindlePref$schematype = typeof _savedSpindlePrefSchema;

export interface onboardingPrefSchema extends onboardingPref$schematype {}
export interface savedKnotPrefSchema extends savedKnotPref$schematype {}
export interface savedServiceSchema extends savedService$schematype {}
export interface savedSpindlePrefSchema extends savedSpindlePref$schematype {}

export const onboardingPrefSchema =
  _onboardingPrefSchema as onboardingPrefSchema;
export const savedKnotPrefSchema = _savedKnotPrefSchema as savedKnotPrefSchema;
export const savedServiceSchema = _savedServiceSchema as savedServiceSchema;
export const savedSpindlePrefSchema =
  _savedSpindlePrefSchema as savedSpindlePrefSchema;

export interface OnboardingPref extends v.InferInput<
  typeof onboardingPrefSchema
> {}
export interface SavedKnotPref extends v.InferInput<
  typeof savedKnotPrefSchema
> {}
export interface SavedService extends v.InferInput<typeof savedServiceSchema> {}
export interface SavedSpindlePref extends v.InferInput<
  typeof savedSpindlePrefSchema
> {}
